//! The versioned object-array write loop stores Numbers raw, without the
//! snapshot log. Its targets may still hold references, so its guards refuse
//! while a full cycle marks and the loop keeps to the ordinary, logging stores.

use super::super::*;
use super::support::*;
use crate::object::property_ops::put_value::{
    js_object_array_keytable_write_guard, js_object_array_numeric_write_guard,
};

fn boxed(ptr: *const u8) -> f64 {
    f64::from_bits(ptr_bits(ptr as usize))
}

thread_local! {
    static KEY_READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

extern "C" fn key_getter(
    callee: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    KEY_READS.with(|reads| reads.set(reads.get() + 1));
    crate::closure::js_closure_get_capture_f64(callee, 0)
}

#[test]
fn the_object_array_loop_guards_refuse_while_a_cycle_marks() {
    let _guard = GcTestIsolationGuard::new();
    let _no_gc = GcSuppressScope::new();
    incremental_mark_barrier_disable();
    const CLASS: u32 = 0x5c68_0a;
    let names = b"satb_loop_a\0satb_loop_v\0";
    let keys =
        crate::object::js_build_class_keys_array(CLASS, 2, names.as_ptr(), names.len() as u32, 0);
    let boxes: Vec<f64> = (0..2)
        .map(|_| {
            let object = crate::object::js_object_alloc_class_inline_keys(CLASS, 0, 2, keys);
            boxed(object.cast())
        })
        .collect();
    let array = boxed(crate::array::js_array_from_f64(boxes.as_ptr(), 2).cast());
    let names: Vec<f64> = (0..2)
        .map(|slot| f64::from_bits(crate::array::js_array_get(keys, slot).bits()))
        .collect();
    let table = boxed(crate::array::js_array_from_f64(names.as_ptr(), 2).cast());

    let ask = || {
        let mut lanes = [-7i64; 2];
        let by_table = js_object_array_keytable_write_guard(array, table, 2, 2, lanes.as_mut_ptr());
        let fixed = js_object_array_numeric_write_guard(array, names[0], names[1], 0.0, 0.0, 2, 2);
        (by_table, lanes, fixed)
    };
    let licensed = (1, [1, 2], 2 << 16 | 1);
    assert!(!satb_marking());
    assert_eq!(ask(), licensed, "the loops are licensed with no cycle");
    let valid_ptrs = ValidPointerSet::new();
    {
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        assert!(satb_marking());
        assert_eq!(ask(), (0, [-7; 2], 0), "refused, with no lane published");
    }
    assert!(!satb_marking());
    assert_eq!(ask(), licensed, "licensed again after the cycle");
}

/// The ordinary loop reads the table itself, so a refusal after a getter ran
/// would run it once too often, and a licence would run it only once.
#[test]
fn the_key_table_guard_refuses_an_accessor_or_a_hole_without_reading_it() {
    let _guard = GcTestIsolationGuard::new();
    let _no_gc = GcSuppressScope::new();
    incremental_mark_barrier_disable();
    const CLASS: u32 = 0x5c68_0b;
    let names = b"table_get_a\0table_get_v\0";
    let keys =
        crate::object::js_build_class_keys_array(CLASS, 2, names.as_ptr(), names.len() as u32, 0);
    let object = crate::object::js_object_alloc_class_inline_keys(CLASS, 0, 2, keys);
    let array = boxed(crate::array::js_array_from_f64([boxed(object.cast())].as_ptr(), 1).cast());
    let names: Vec<f64> = (0..2)
        .map(|slot| f64::from_bits(crate::array::js_array_get(keys, slot).bits()))
        .collect();
    let new_table = || crate::array::js_array_from_f64(names.as_ptr(), 2);
    let ask = |table: *mut crate::array::ArrayHeader| {
        let mut lanes = [-7i64; 2];
        let answer = js_object_array_keytable_write_guard(
            array,
            boxed(table.cast()),
            2,
            1,
            lanes.as_mut_ptr(),
        );
        (answer, lanes)
    };
    let refused = (0, [-7; 2]);

    let frozen = new_table();
    crate::object::js_object_freeze(boxed(frozen.cast()));
    assert_eq!(ask(frozen), (1, [1, 2]), "a frozen table holds its keys");

    let holey = new_table();
    // SAFETY: slot 1 is inside the two-element array built above.
    unsafe {
        *(crate::array::array_elements_ptr(holey) as *mut u64).add(1) = crate::value::TAG_HOLE
    };
    assert_eq!(ask(holey), refused, "a hole reads the prototype chain");

    let table = new_table();
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(key_getter, 0), 1);
    crate::closure::js_closure_set_capture_f64(getter, 0, names[1]);
    crate::object::js_object_define_accessor(
        boxed(table.cast()),
        crate::value::js_nanbox_string(crate::string::js_string_from_bytes(b"1".as_ptr(), 1) as i64),
        boxed(getter.cast()),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    KEY_READS.with(|reads| reads.set(0));
    assert_eq!(ask(table), refused);
    let valid_ptrs = ValidPointerSet::new();
    {
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        assert!(satb_marking());
        assert_eq!(ask(table), refused);
    }
    assert_eq!(KEY_READS.with(std::cell::Cell::get), 0, "no getter ran");
    assert_eq!(
        crate::array::js_array_get(table, 1).bits(),
        names[1].to_bits()
    );
    assert_eq!(
        KEY_READS.with(std::cell::Cell::get),
        1,
        "the getter is live"
    );
}
