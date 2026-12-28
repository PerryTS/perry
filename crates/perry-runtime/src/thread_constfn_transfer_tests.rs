//! Real serializer/rebuilder gates, not synthetic seed-id equality.
use super::*;
use crate::codegen_abi::LayoutWord;
use crate::object::{field_rep, shapes, static_shapes};

const PACKED: &[u8] = b"cfwire_method\0cfwire_number\0";
const FINAL: u32 = crate::object::static_shapes::fixtures::fixture_word(0x7971);
const BASE: u32 = crate::object::static_shapes::fixtures::fixture_word(0x7972);
const REP: u64 = field_rep::REP_SPECIAL | (field_rep::REP_F64 << 2);

extern "C" fn capture_body(c: *const ClosureHeader, _this: closure::JsThis) -> f64 {
    f64::from_bits(closure::js_closure_get_capture_bits(c, 0))
}
fn info() -> *const closure::JsFunctionInfo {
    crate::fn_info!(capture_body, 0; with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE))
}
fn seed_final() {
    let entries = [static_shapes::ConstFnStaticEntry {
        slot: 0,
        info: info(),
    }];
    assert_eq!(
        static_shapes::fixtures::fixture_shape_seed_plain_constfn(
            FINAL,
            PACKED.as_ptr(),
            PACKED.len() as u32,
            2,
            2,
            REP,
            entries.as_ptr(),
            1
        ),
        FINAL
    );
}
unsafe fn wire() -> SerializedValue {
    let scope = gc::RuntimeHandleScope::new();
    seed_final();
    assert_eq!(
        static_shapes::fixtures::fixture_shape_seed_plain(
            BASE,
            PACKED.as_ptr(),
            PACKED.len() as u32,
            2,
            2,
            field_rep::REP_F64 << 2
        ),
        BASE
    );
    let keys = static_shapes::canonical_keys_for_names(&[b"cfwire_method", b"cfwire_number"]);
    let keys = scope.root_raw_mut_ptr(keys.arr() as *mut crate::array::ArrayHeader);
    let mut objects = Vec::new();
    for n in [17.0f64, 29.0] {
        let object = keys.with_mut_ptr(|keys_ptr| {
            crate::object::alloc_plain::alloc_plain_record_inline_keys_stamped(
                2,
                keys_ptr,
                LayoutWord(BASE),
            )
        });
        let object = scope.root_raw_mut_ptr(object);
        let birth = object
            .with_mut_ptr(|object_ptr| shapes::object_shape_descriptor(object_ptr))
            .unwrap();
        assert_eq!(
            object.with_mut_ptr(|object_ptr| shapes::object_shape_stamp(object_ptr)),
            LayoutWord(BASE),
            "plain birth must use the installed carrier"
        );
        assert_eq!(birth.object_kind, shapes::ShapeObjectKind::Ordinary);
        assert_eq!(birth.rep, field_rep::REP_F64 << 2);
        assert_eq!(
            birth.special_constfn_mask, 0,
            "allocation must stay Any/F64"
        );
        let c = scope.root_raw_mut_ptr(closure::js_closure_alloc(info(), 1));
        c.with_mut_ptr(|c_ptr| closure::js_closure_set_capture_bits(c_ptr, 0, n.to_bits()));
        object.with_mut_ptr(|object_ptr| {
            crate::object::store_object_field_slot(
                object_ptr,
                0,
                c.with_mut_ptr::<u8, _>(|c_ptr| JSValue::object_ptr(c_ptr))
                    .bits(),
            )
        });
        object.with_mut_ptr(|object_ptr| {
            crate::object::store_object_field_slot(object_ptr, 1, n.to_bits())
        });
        let entries = [static_shapes::ConstFnStaticEntry {
            slot: 0,
            info: info(),
        }];
        let obj = object.with_mut_ptr::<crate::object::ObjectHeader, _>(|object_ptr| {
            static_shapes::js_object_finalize_constfn_static(
                object_ptr as usize as u64,
                FINAL,
                PACKED.as_ptr(),
                PACKED.len() as u32,
                2,
                2,
                0,
                REP,
                entries.as_ptr(),
                1,
            )
        }) as usize as *mut crate::object::ObjectHeader;
        assert_eq!(
            shapes::object_shape_stamp(obj),
            LayoutWord(FINAL),
            "source must carry the real final shape"
        );
        let serialized = serialize_nanbox_for_thread(JSValue::object_ptr(obj.cast()).bits());
        assert!(
            matches!(
                &serialized,
                SerializedValue::Object {
                    final_constfn: Some(_),
                    parent_class_id: 0,
                    ..
                }
            ),
            "wire must carry scalar body facts and no ShapeId"
        );
        objects.push(serialized);
    }
    SerializedValue::Array(objects)
}
fn replay(seed_first: bool, production_seed: bool) {
    crate::gc::initialize_runtime_fixture();
    let payload = unsafe { wire() };
    let seed = shapes::worker_shape_seed();
    std::thread::spawn(move || unsafe {
        crate::gc::initialize_runtime_fixture();
        if seed_first {
            seed_final();
        }
        if production_seed {
            shapes::install_worker_shape_seed(&seed);
        }
        let bits = deserialize_nanbox_on_current_thread(&payload);
        let array = JSValue::from_bits(bits).as_pointer::<crate::array::ArrayHeader>();
        let scope = gc::RuntimeHandleScope::new();
        let array = scope.root_raw_mut_ptr(array as *mut crate::array::ArrayHeader);
        let mut ids = Vec::new();
        let mut cells = Vec::new();
        for (slot, expected) in [17.0, 29.0].into_iter().enumerate() {
            let object = JSValue::from_bits(
                array
                    .with_mut_ptr(|array_ptr| {
                        crate::array::js_array_get_f64(array_ptr, slot as u32)
                    })
                    .to_bits(),
            )
            .as_pointer::<crate::object::ObjectHeader>();
            let id = shapes::object_shape_stamp(object);
            let d = shapes::shape_descriptor_for_word(id).unwrap();
            assert_eq!(d.rep, REP, "F64 and CF must both survive reconstruction");
            assert_eq!(d.constfn_infos()[0].info, info() as usize as u64);
            let fields = (object as *const u8)
                .add(std::mem::size_of::<crate::object::ObjectHeader>())
                as *const u64;
            let c = JSValue::from_bits(*fields).as_pointer::<ClosureHeader>();
            assert_eq!(capture_body(c, closure::JsThis::UNDEFINED), expected);
            assert_eq!(f64::from_bits(*fields.add(1)), expected);
            ids.push(id);
            cells.push(c as usize);
        }
        assert_eq!(
            ids[0], ids[1],
            "same static body shares facts across fresh closures"
        );
        assert_ne!(
            cells[0], cells[1],
            "rebuilt closures must keep distinct captures"
        );
        if seed_first || production_seed {
            assert_eq!(ids[0], LayoutWord(FINAL));
        } else {
            assert!(!shapes::is_static_layout_word((ids[0]).0));
            assert!(shapes::shape_is_retired(LayoutWord(FINAL)));
            // Object-first must keep its old carriers valid when the external
            // static id arrives, and subsequent reconstructions use that id.
            shapes::install_worker_shape_seed(&seed);
            let bits = deserialize_nanbox_on_current_thread(&payload);
            let array = JSValue::from_bits(bits).as_pointer::<crate::array::ArrayHeader>();
            let obj = JSValue::from_bits(crate::array::js_array_get_f64(array, 0).to_bits())
                .as_pointer::<crate::object::ObjectHeader>();
            assert_eq!(shapes::object_shape_stamp(obj), LayoutWord(FINAL));
            assert!(shapes::shape_descriptor_for_word(ids[0]).is_some());
        }
    })
    .join()
    .expect("receiver agent");
}
#[test]
fn constfn_transfer_seed_first_keeps_bodies_captures_and_numeric_rep() {
    let _lock = gc::global_side_table_test_lock();
    replay(true, false);
}
#[test]
fn constfn_transfer_object_first_mints_locally_then_installs_external_facts() {
    let _lock = gc::global_side_table_test_lock();
    replay(false, false);
}
#[test]
fn constfn_transfer_production_worker_seed_preserves_body_metadata() {
    let _lock = gc::global_side_table_test_lock();
    replay(false, true);
}

#[test]
fn constfn_transfer_refuses_rebuilt_numeric_contradiction() {
    let _lock = gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    let mut payload = unsafe { wire() };
    let SerializedValue::Array(objects) = &mut payload else {
        unreachable!()
    };
    let SerializedValue::Object { fields, .. } = &mut objects[0] else {
        unreachable!()
    };
    fields[1] = SerializedValue::Inline(TAG_TRUE);
    std::thread::spawn(move || unsafe {
        crate::gc::initialize_runtime_fixture();
        seed_final();
        let bits = deserialize_nanbox_on_current_thread(&payload);
        let array = JSValue::from_bits(bits).as_pointer::<crate::array::ArrayHeader>();
        let object = JSValue::from_bits(crate::array::js_array_get_f64(array, 0).to_bits())
            .as_pointer::<crate::object::ObjectHeader>();
        let d = shapes::object_shape_descriptor(object).unwrap();
        assert_ne!(shapes::object_shape_stamp(object), LayoutWord(FINAL));
        assert_eq!(
            d.special_constfn_mask, 0,
            "a wire fact cannot override a current field value"
        );
    })
    .join()
    .expect("receiver agent");
}

#[test]
fn constfn_transfer_does_not_resurrect_a_deprecated_final_body_fact() {
    let _lock = gc::global_side_table_test_lock();
    std::thread::spawn(move || unsafe {
        crate::gc::initialize_runtime_fixture();
        let payload = wire();
        let scope = gc::RuntimeHandleScope::new();
        let bits = deserialize_nanbox_on_current_thread(&payload);
        let arr = scope.root_raw_mut_ptr(
            JSValue::from_bits(bits).as_pointer::<crate::array::ArrayHeader>()
                as *mut crate::array::ArrayHeader,
        );
        let obj = JSValue::from_bits(
            arr.with_mut_ptr(|arr_ptr| crate::array::js_array_get_f64(arr_ptr, 0))
                .to_bits(),
        )
        .as_pointer::<crate::object::ObjectHeader>()
            as *mut crate::object::ObjectHeader;
        assert_eq!(shapes::object_shape_stamp(obj), LayoutWord(FINAL));
        crate::object::store_object_field_slot(obj, 0, TAG_TRUE);
        assert_eq!(
            shapes::shape_descriptor_for_word(LayoutWord(FINAL))
                .unwrap()
                .deprecation_targets()
                .1,
            1
        );
        let bits = deserialize_nanbox_on_current_thread(&payload);
        let arr = JSValue::from_bits(bits).as_pointer::<crate::array::ArrayHeader>();
        let obj = JSValue::from_bits(crate::array::js_array_get_f64(arr, 0).to_bits())
            .as_pointer::<crate::object::ObjectHeader>();
        assert_ne!(
            shapes::object_shape_stamp(obj),
            LayoutWord(FINAL),
            "a learned final record cannot be republished on a new receiver"
        );
        assert_eq!(
            shapes::object_shape_descriptor(obj)
                .unwrap()
                .special_constfn_mask,
            0
        );
    })
    .join()
    .expect("isolated deprecation agent");
}

/// Replays worker-producer.ts's compiler wire: class header2 is a registered
/// closed-literal shape, x is F64 slot0, m is ConstFn slot1, and the finalizer
/// is passed plain class0. Sharing the image must precede shape-seed install.
#[test]
fn constfn_transfer_compiled_anon_header_preserves_actual_worker_wire() {
    const ANON: u32 = 2;
    const ANON_BASE: u32 = crate::object::static_shapes::fixtures::fixture_word(0x3c);
    const ANON_FINAL: u32 = crate::object::static_shapes::fixtures::fixture_word(0x46);
    const NAMES: &[u8] = b"x\0m\0";
    const ANON_REP: u64 = field_rep::REP_F64 | (field_rep::REP_SPECIAL << 2);
    fn arrow_info() -> *const closure::JsFunctionInfo {
        crate::fn_info!(capture_body, 0; with_declared(0), with_length(0),
            with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE
                | closure::FN_ARROW | closure::FN_STRICT))
    }
    let _lock = gc::global_side_table_test_lock();
    std::thread::spawn(move || unsafe {
        crate::object::class_image::enter_current_thread_image();
        crate::gc::initialize_runtime_fixture();
        crate::object::declarations::test_declare_anonymous(ANON);
        assert!(crate::object::declarations::class_is_anonymous(ANON));
        assert_eq!(shapes::class_proto_id(ANON), shapes::class_proto_id(0));
        // The producer flags are the compiled body bits; #13442 added the
        // metadata-identity tail bit, which every fn_info! info now carries.
        assert_eq!(
            (*arrow_info()).flags & !crate::codegen_abi::FN_HAS_METADATA,
            6200,
            "actual producer info flags"
        );
        assert_eq!(
            static_shapes::fixtures::fixture_shape_seed_plain(
                ANON_BASE,
                NAMES.as_ptr(),
                NAMES.len() as u32,
                2,
                2,
                field_rep::REP_F64,
            ),
            ANON_BASE,
        );
        let entries = [static_shapes::ConstFnStaticEntry {
            slot: 1,
            info: arrow_info(),
        }];
        assert_eq!(
            static_shapes::fixtures::fixture_shape_seed_plain_constfn(
                ANON_FINAL,
                NAMES.as_ptr(),
                NAMES.len() as u32,
                2,
                2,
                ANON_REP,
                entries.as_ptr(),
                1,
            ),
            ANON_FINAL,
        );
        let scope = gc::RuntimeHandleScope::new();
        let keys = crate::object::js_build_class_keys_array(
            ANON,
            2,
            NAMES.as_ptr(),
            NAMES.len() as u32,
            field_rep::REP_F64,
        ) as usize as *mut crate::array::ArrayHeader;
        let keys = scope.root_raw_mut_ptr(keys);
        let mut objects = Vec::new();
        for number in [17.0f64, 29.0] {
            let object = scope.root_raw_mut_ptr(keys.with_mut_ptr(|keys_ptr| {
                crate::object::js_object_alloc_class_inline_keys_stamped(
                    ANON,
                    0,
                    2,
                    keys_ptr,
                    ANON_BASE,
                    field_rep::REP_F64,
                )
            }));
            let cell = scope.root_raw_mut_ptr(closure::js_closure_alloc(arrow_info(), 1));
            cell.with_mut_ptr(|cell_ptr| {
                closure::js_closure_set_capture_bits(cell_ptr, 0, number.to_bits())
            });
            object.with_mut_ptr(|object_ptr| {
                crate::object::store_object_field_slot(object_ptr, 0, number.to_bits())
            });
            object.with_mut_ptr(|object_ptr| {
                crate::object::store_object_field_slot(
                    object_ptr,
                    1,
                    cell.with_mut_ptr::<u8, _>(|cell_ptr| JSValue::pointer(cell_ptr))
                        .bits(),
                )
            });
            let object = object.with_mut_ptr::<crate::object::ObjectHeader, _>(|object_ptr| {
                static_shapes::js_object_finalize_constfn_static(
                    object_ptr as usize as u64,
                    ANON_FINAL,
                    NAMES.as_ptr(),
                    NAMES.len() as u32,
                    2,
                    2,
                    0,
                    ANON_REP,
                    entries.as_ptr(),
                    1,
                )
            }) as usize as *mut crate::object::ObjectHeader;
            assert_eq!(
                (*object).class_id,
                ANON,
                "real producer header must survive"
            );
            assert_eq!(shapes::object_shape_stamp(object), LayoutWord(ANON_FINAL));
            let payload = serialize_nanbox_for_thread(JSValue::pointer(object.cast()).bits());
            assert!(
                matches!(&payload, SerializedValue::Object {
                class_id: ANON, parent_class_id: 0, final_constfn: Some(_), keys: Some(names), ..
            } if names == &vec![b"x".to_vec(), b"m".to_vec()]),
                "actual anonymous producer must publish final wire facts"
            );
            objects.push(payload);
        }
        let image = crate::object::class_image::current_image_handle();
        let seed = shapes::worker_shape_seed();
        std::thread::spawn(move || {
            crate::object::class_image::adopt_image(image);
            let agent = crate::agent::enter_worker_agent();
            gc::ensure_gc_initialized();
            shapes::install_worker_shape_seed(&seed);
            assert_eq!(
                shapes::shape_descriptor_for_word(LayoutWord(ANON_FINAL))
                    .unwrap()
                    .rep,
                ANON_REP
            );
            assert_eq!(shapes::class_proto_id(ANON), shapes::class_proto_id(0));
            let handles = gc::RuntimeHandleScope::new();
            let mut cells = Vec::new();
            for (payload, expected) in objects.iter().zip([17.0, 29.0]) {
                let bits = deserialize_nanbox_on_current_thread(payload);
                let object = handles.root_raw_mut_ptr(
                    JSValue::from_bits(bits).as_pointer::<crate::object::ObjectHeader>()
                        as *mut crate::object::ObjectHeader,
                );
                object.with_mut_ptr::<crate::object::ObjectHeader, _>(|object| {
                    assert_eq!((*object).class_id, ANON);
                    assert_eq!(
                        shapes::object_shape_stamp(object),
                        LayoutWord(ANON_FINAL),
                        "worker must republish actual final facts after validating current slots"
                    );
                    let d = shapes::object_shape_descriptor(object).unwrap();
                    assert_eq!(d.rep, ANON_REP);
                    assert_eq!(d.special_constfn_mask, 2);
                    assert_eq!(
                        d.constfn_infos(),
                        &[shapes::ConstFnSlotInfo {
                            slot: 1,
                            info: arrow_info() as usize as u64,
                        }]
                    );
                    let fields = (object as *const u8)
                        .add(std::mem::size_of::<crate::object::ObjectHeader>())
                        as *const u64;
                    assert_eq!(f64::from_bits(*fields), expected);
                    let cell = JSValue::from_bits(*fields.add(1)).as_pointer::<ClosureHeader>();
                    assert_eq!(capture_body(cell, closure::JsThis::UNDEFINED), expected);
                    cells.push(cell as usize);
                });
            }
            assert_ne!(cells[0], cells[1], "same body keeps distinct captures");
            let mut contradiction = objects.remove(0);
            let SerializedValue::Object { fields, .. } = &mut contradiction else {
                unreachable!()
            };
            fields[0] = SerializedValue::Inline(TAG_TRUE);
            let bits = deserialize_nanbox_on_current_thread(&contradiction);
            let object = JSValue::from_bits(bits).as_pointer::<crate::object::ObjectHeader>();
            assert_eq!(
                shapes::object_shape_descriptor(object)
                    .unwrap()
                    .special_constfn_mask,
                0,
                "wire cannot override a contradictory current numeric lane"
            );
            drop(handles);
            crate::agent::retire_agent(agent);
        })
        .join()
        .expect("actual anonymous receiving worker");
    })
    .join()
    .expect("isolated compiled producer image");
}
