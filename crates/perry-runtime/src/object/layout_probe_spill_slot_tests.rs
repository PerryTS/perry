//! `spill_slot` names the spill field of a DATA key stored past the inline
//! slots, and never of an accessor: an accessor's pair is read through its
//! own entry, so a data load of its slot would read the pair as the value.
//! The index derivation (`derive_word`) also routes accessor positions
//! elsewhere, so no program reads a wrong value when this test is missing;
//! the test is the only observer of the accessor arm.
use super::*;

unsafe fn atom(name: &str) -> (u64, u64) {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let key = crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0);
    (crate::JSValue::string_ptr(key).bits(), hash)
}

extern "C" fn getter_body(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn spill_slot_names_data_keys_past_the_inline_slots_and_no_accessor() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| unsafe {
            crate::gc::initialize_runtime_fixture();
            let _no_move = crate::gc::GcSuppressScope::new();
            let object = crate::object::js_object_alloc(0, 1);
            crate::object::mark_object_plain_ordinary(object);
            let cap = crate::object::object_inline_capacity(object) as usize;
            let this = f64::from_bits(crate::value::js_nanbox_pointer(object as i64).to_bits());
            // `cap + 2` data keys, then an accessor, then a data key behind it:
            // the accessor and the data keys around it are all past the
            // inline slots.
            let mut data = Vec::new();
            for i in 0..cap + 2 {
                let (key, _) = atom(&format!("spill_slot_data_{i}"));
                crate::object::js_object_set_field_by_name(
                    object,
                    (key & POINTER_MASK) as *const crate::StringHeader,
                    i as f64,
                );
                data.push(key);
            }
            let (acc, _) = atom("spill_slot_accessor");
            let get = crate::closure::js_closure_alloc(
                Box::leak(Box::new(crate::closure::JsFunctionInfo::of(
                    getter_body as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
                ))),
                0,
            );
            crate::object::object_ops::js_object_define_get_accessor(
                this,
                f64::from_bits(acc),
                f64::from_bits(crate::value::js_nanbox_pointer(get as i64).to_bits()),
            );
            let (tail, _) = atom("spill_slot_data_tail");
            crate::object::js_object_set_field_by_name(
                object,
                (tail & POINTER_MASK) as *const crate::StringHeader,
                -1.0,
            );
            data.push(tail);

            let record = record_of(test_dir(), perry_abi::LayoutWord((*object).parent_class_id));
            assert!(!record.is_null() && (*record).present());
            let rec = &*record;
            assert_ne!(
                rec.summary() & crate::object::key_attrs::SUMMARY_ACCESSOR,
                0,
                "the record knows it holds an accessor"
            );
            let keys = rec.keys as usize as *const crate::array::ArrayHeader;
            let words = crate::array::array_elements_ptr(keys) as *const u64;
            let position = |key: u64| {
                (0..rec.logical_key_count)
                    .find(|&i| *words.add(i as usize) == key)
                    .expect("the key is listed")
            };

            let acc_pos = position(acc);
            let acc_slot = crate::object::key_attrs::key_storage_slot(keys, acc_pos);
            assert!(
                acc_slot != NO_LOAD && acc_slot >= rec.live_inline_slot_count,
                "the accessor's pair is stored past the inline slots (slot {acc_slot}, \
                 inline {})",
                rec.live_inline_slot_count
            );
            assert_ne!(
                crate::object::key_attrs::keys_entry(keys, acc_pos)
                    & crate::object::key_attrs::ENTRY_ACCESSOR_MASK,
                0
            );
            assert_eq!(
                spill_slot(rec, keys, acc_pos),
                None,
                "an accessor has no data load, spilled or not"
            );

            let mut spilled = 0;
            for key in data {
                let pos = position(key);
                let slot = crate::object::key_attrs::key_storage_slot(keys, pos);
                if slot >= rec.live_inline_slot_count {
                    spilled += 1;
                    assert_eq!(spill_slot(rec, keys, pos), Some(slot));
                } else {
                    assert_eq!(spill_slot(rec, keys, pos), None);
                }
            }
            assert!(spilled >= 2, "data keys were spilled: {spilled}");
        })
        .unwrap()
        .join()
        .unwrap();
}
