//! The named delete shape step (`shapes_delete_step`): slot moves, the weak
//! per-position edge, lane and ConstFn shifts, the old-receiver barrier
//! replay, and the computed-key delete that stays in dictionary mode.

use super::*;
use crate::object::shapes::LayoutFacts;

use crate::object::{ObjectHeader, js_object_alloc_null_proto, js_object_get_field_by_name};

unsafe fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::intern_ascii_literal(name.as_bytes()) as *mut _
}

unsafe fn str_value(text: &str) -> f64 {
    f64::from_bits(
        crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
            text.as_ptr(),
            text.len() as u32,
        ) as i64)
        .to_bits(),
    )
}

/// A null-prototype object with own keys `names` (values from `value`).
unsafe fn object_with(names: &[&str], value: impl Fn(usize) -> f64) -> *mut ObjectHeader {
    let obj = js_object_alloc_null_proto(0, names.len() as u32);
    for (i, name) in names.iter().enumerate() {
        crate::object::js_object_set_field_by_name(obj, key(name), value(i));
    }
    obj
}

unsafe fn own_keys(obj: *const ObjectHeader) -> Vec<String> {
    let record = shape_record_for_word(object_shape_stamp(obj)).expect("a shaped receiver");
    let view = record.keys_view();
    let (slots, _) = crate::object::keys_array_dense_slots_resolved(view.arr());
    (0..record.logical_key_count() as usize)
        .map(|i| {
            let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let v = crate::JSValue::from_bits((*slots.add(i)).to_bits());
            String::from_utf8(
                crate::string::js_string_key_bytes(v, &mut buf)
                    .unwrap()
                    .to_vec(),
            )
            .unwrap()
        })
        .collect()
}

unsafe fn step(obj: *mut ObjectHeader, name: &str) -> bool {
    matches!(try_delete_named_step(obj, key(name)), NamedDelete::Done(1))
}

#[test]
fn a_named_delete_moves_later_slots_and_a_sibling_reuses_the_edge() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let names = ["dstep_a", "dstep_b", "dstep_c", "dstep_d"];
        let first = object_with(&names, |i| i as f64 + 1.0);
        let second = object_with(&names, |i| i as f64 + 1.0);
        let before = object_shape_stamp(first);
        assert_eq!(object_shape_stamp(second), before, "premise: one shape");
        assert!(step(first, "dstep_b"));
        let after = object_shape_stamp(first);
        assert_ne!(after, before);
        assert!(
            !crate::object::overflow::has_overflow(first),
            "no dictionary"
        );
        assert_eq!(own_keys(first), ["dstep_a", "dstep_c", "dstep_d"]);
        for (name, v) in [("dstep_a", 1.0), ("dstep_c", 3.0), ("dstep_d", 4.0)] {
            assert_eq!(js_object_get_field_by_name(first, key(name)).as_number(), v);
        }
        assert_eq!(
            js_object_get_field_by_name(first, key("dstep_b")).bits(),
            crate::value::TAG_UNDEFINED
        );
        let record = shape_record_for_word(after).unwrap();
        assert_eq!(record.live_inline_slot_count(), 4, "the object's slots");
        assert_eq!((*record.0.as_ptr()).position_bound_raw(), 3, "positional");
        let from = ShapeSlab::agent_record_for_word_present(before).unwrap();
        assert_eq!((*from).delete_target(1), after, "the edge is on S");
        assert_eq!((*from).delete_target(2), LayoutWord(0), "one edge per key");
        assert!(step(second, "dstep_b"));
        assert_eq!(
            object_shape_stamp(second),
            after,
            "the sibling takes the edge"
        );
        // Another key from S is another edge, never the first one.
        let third = object_with(&names, |i| i as f64 + 1.0);
        assert!(step(third, "dstep_c"));
        assert_ne!(object_shape_stamp(third), after);
        assert_eq!(own_keys(third), ["dstep_a", "dstep_b", "dstep_d"]);
        assert_eq!(
            js_object_get_field_by_name(third, key("dstep_d")).as_number(),
            4.0
        );
        // Delete down to empty and add again.
        for name in ["dstep_a", "dstep_c", "dstep_d"] {
            let _ =
                step(first, name) || crate::object::js_object_delete_field(first, key(name)) == 1;
        }
        assert_eq!(
            js_object_get_field_by_name(first, key("dstep_d")).bits(),
            crate::value::TAG_UNDEFINED
        );
        crate::object::js_object_set_field_by_name(first, key("dstep_b"), 9.0);
        assert_eq!(
            js_object_get_field_by_name(first, key("dstep_b")).as_number(),
            9.0
        );
    }
}

/// Does the layout of `obj` fit the object?
unsafe fn slots_fit(obj: *const ObjectHeader) -> bool {
    shape_record_for_word(object_shape_stamp(obj))
        .unwrap()
        .live_inline_slot_count()
        <= crate::object::object_physical_capacity(obj)
}

/// A key added after a delete is an edge of the wide object only: objects
/// that reach the same keys with fewer slots place the key for themselves.
#[test]
fn a_key_added_after_a_delete_is_not_shared_with_narrower_objects() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let set = crate::object::js_object_set_field_by_name;
    for text in [false, true] {
        unsafe {
            let value = |i: usize| {
                if text {
                    str_value(["one", "two", "three"][i])
                } else {
                    i as f64 + 0.5
                }
            };
            let wide = object_with(&["dwide_a", "dwide_b", "dwide_c"], value);
            let stamp = object_shape_stamp(wide);
            assert!(step(wide, "dwide_a"));
            let record = shape_record_for_word(object_shape_stamp(wide)).unwrap();
            assert_eq!(record.logical_key_count(), 2);
            assert_eq!(record.live_inline_slot_count(), 3, "the object's slots");
            set(wide, key("dwide_a"), value(0));
            assert!(slots_fit(wide));
            // Deleting and adding again walks the same few layouts.
            let turn = object_shape_stamp(wide);
            assert_ne!(turn, stamp, "another key order");
            for name in ["dwide_b", "dwide_c", "dwide_a"] {
                assert!(step(wide, name));
                set(wide, key(name), value(1));
            }
            assert_eq!(object_shape_stamp(wide), turn);

            let narrow: Vec<_> = (0..3)
                .map(|_| {
                    let obj = js_object_alloc_null_proto(0, 2);
                    set(obj, key("dwide_b"), value(1));
                    set(obj, key("dwide_c"), value(2));
                    set(obj, key("dwide_a"), value(0));
                    obj
                })
                .collect();
            for &obj in &narrow {
                assert!(slots_fit(obj));
                assert_eq!(own_keys(obj), ["dwide_b", "dwide_c", "dwide_a"]);
                for (name, i) in [("dwide_b", 1), ("dwide_c", 2), ("dwide_a", 0)] {
                    let found = js_object_get_field_by_name(obj, key(name)).bits();
                    let found = f64::from_bits(found);
                    if text {
                        assert_eq!(crate::value::js_is_truthy(found), 1);
                        assert_eq!(
                            crate::value::js_jsvalue_equals(found, value(i)),
                            1,
                            "{name}"
                        );
                    } else {
                        assert_eq!(found, value(i), "{name}");
                    }
                }
            }
        }
    }
}

/// Objects with and without room for the added key take turns on one layout:
/// each keeps its values, and the layouts made do not grow with the objects.
#[test]
fn objects_of_two_sizes_take_turns_on_one_layout() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let set = crate::object::js_object_set_field_by_name;
    unsafe {
        let build = |slots: u32, i: usize| {
            let obj = js_object_alloc_null_proto(0, slots);
            set(obj, key("dturn_a"), i as f64 + 0.25);
            set(obj, key("dturn_b"), i as f64 + 0.5);
            // The layout of an object with two slots.
            publish_object_live_slot_count(obj, 2);
            let before = object_shape_stamp(obj);
            set(obj, key("dturn_c"), i as f64 + 0.75);
            (obj, before)
        };
        let (wide, start) = build(3, 0);
        let mut objects = vec![wide];
        for i in 1..2000 {
            // Runs of narrow objects, then one with room.
            let (obj, before) = build(if i % 10 == 9 { 3 } else { 2 }, i);
            assert_eq!(before, start, "premise: one layout before the add");
            objects.push(obj);
        }
        let mut after: Vec<u32> = Vec::new();
        for (i, &obj) in objects.iter().enumerate() {
            assert!(slots_fit(obj), "object {i}");
            for (name, part) in [("dturn_a", 0.25), ("dturn_b", 0.5), ("dturn_c", 0.75)] {
                assert_eq!(
                    js_object_get_field_by_name(obj, key(name)).as_number(),
                    i as f64 + part,
                    "object {i} {name}"
                );
            }
            after.push(object_shape_stamp(obj).0);
        }
        after.sort_unstable();
        after.dedup();
        assert!(after.len() <= 2, "one layout for each size: {after:x?}");
    }
}

/// A cached layout that does not fit the object is not installed.
#[test]
fn a_cached_layout_that_does_not_fit_is_declined() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = object_with(&["dfits_a", "dfits_b"], |i| i as f64);
        let from = object_shape_stamp(obj);
        let d = shape_descriptor_for_word(from).unwrap();
        let room = crate::object::object_physical_capacity(obj);
        let layout = |live| {
            publish_shape_result(shape_descriptor_ensure_with_rep(
                d.keys_view(),
                LayoutFacts {
                    logical_key_count: d.logical_key_count,
                    live_inline_slot_count: live,
                    semantic_generation: d.semantic_generation,
                    object_kind: d.object_kind,
                    hole_count: 0,
                    proto_id: d.proto_id,
                },
                receiver_facts_of_current(obj, &d),
                field_rep::REP_ANY,
                None,
            ))
        };
        let (wide, fits) = (layout(room + 1), layout(room));
        assert!(!install_cached_object_shape_transition(
            obj,
            from,
            wide,
            d.keys_view()
        ));
        assert_eq!(object_shape_stamp(obj), from, "unchanged");
        assert!(install_cached_object_shape_transition(
            obj,
            from,
            fits,
            d.keys_view()
        ));
        assert_eq!(object_shape_stamp(obj), fits);
    }
}

#[test]
fn a_pruned_edge_is_minted_again() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let names = ["dprune_a", "dprune_b", "dprune_c"];
        let obj = object_with(&names, |i| i as f64);
        let from = object_shape_stamp(obj);
        let record = ShapeSlab::agent_record_for_word_present(from).unwrap();
        // An id no record holds (ids are never reused): a pruned target.
        let absent = LayoutWord(from.0 ^ 0x00ff_f000);
        assert!(
            ShapeSlab::agent_record_for_word_present(absent).is_none(),
            "premise"
        );
        (*record).note_delete_target(0, 3, absent);
        assert!(step(obj, "dprune_a"));
        let to = object_shape_stamp(obj);
        assert_ne!(to, absent, "a pruned edge is never stamped");
        assert!(ShapeSlab::agent_record_for_word_present(to).is_some());
        assert_eq!(own_keys(obj), ["dprune_b", "dprune_c"]);
        assert_eq!(
            (*record).delete_target(0),
            to,
            "the re-mint rewrites the edge"
        );
    }
}

extern "C" fn body(_: *const crate::closure::ClosureHeader, _: crate::closure::JsThis) -> f64 {
    7.0
}

#[test]
fn constfn_lanes_and_bodies_move_with_their_values() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let info = crate::fn_info!(body, 0; with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE));
        let closure = crate::closure::js_closure_alloc(info, 0);
        let fn_value = crate::value::js_nanbox_pointer(closure as i64);
        let obj = object_with(&["dcf_x", "dcf_y", "dcf_m"], |i| {
            if i == 2 { fn_value } else { i as f64 }
        });
        let before = shape_descriptor_for_word(object_shape_stamp(obj)).unwrap();
        assert_eq!(
            before.special_constfn_mask, 0b100,
            "premise: a ConstFn lane at 2"
        );
        let body_info = before.constfn_infos()[0].info;
        assert!(step(obj, "dcf_x"));
        let after = shape_descriptor_for_word(object_shape_stamp(obj)).unwrap();
        assert_eq!(after.special_constfn_mask, 0b10, "the lane moved to slot 1");
        assert_eq!(after.constfn_infos().len(), 1);
        assert_eq!(after.constfn_infos()[0].slot, 1);
        assert_eq!(after.constfn_infos()[0].info, body_info);
        assert_eq!(after.rep, field_rep::rep_remove_slot(before.rep, 0));
        assert_eq!(
            js_object_get_field_by_name(obj, key("dcf_m")).bits(),
            fn_value.to_bits()
        );
        crate::object::field_rep_store::assert_field_rep_lanes(
            obj,
            shape_record_for_word(object_shape_stamp(obj)),
            2,
        );
    }
}

#[test]
fn rep_remove_slot_shifts_lanes_down() {
    use field_rep::{REP_ANY, REP_F64, REP_SPECIAL};
    let rep = REP_F64 | (REP_SPECIAL << 2) | (REP_ANY << 4) | (REP_F64 << 6);
    assert_eq!(
        field_rep::rep_remove_slot(rep, 1),
        REP_F64 | (REP_ANY << 2) | (REP_F64 << 4)
    );
    assert_eq!(field_rep::rep_remove_slot(rep, 0), rep >> 2);
    assert_eq!(field_rep::rep_remove_slot(rep, 3), rep & 0b11_1111);
    assert_eq!(
        field_rep::rep_remove_slot(0x5555_5555_5555_5555, 31) >> 62,
        0
    );
}

/// A computed key that is not the last stays in dictionary mode (owner
/// Q1): only the program text bounds the records the step mints.
#[test]
fn a_computed_non_last_delete_stays_in_dictionary_mode() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = object_with(&["dcomp_a", "dcomp_b", "dcomp_c"], |i| i as f64);
        let value = crate::value::js_nanbox_pointer(obj as i64);
        let k = crate::string::js_string_from_bytes(b"dcomp_b".as_ptr(), 7);
        assert_eq!(
            crate::object::delete_rest::js_object_delete_field_value(value, k),
            1
        );
        assert!(crate::object::overflow::has_overflow(obj), "a dictionary");
        // The last key of a computed delete keeps the rollback.
        let other = object_with(&["dcomp_a", "dcomp_b", "dcomp_c"], |i| i as f64);
        let before = object_shape_stamp(other);
        let k = crate::string::js_string_from_bytes(b"dcomp_c".as_ptr(), 7);
        assert_eq!(
            crate::object::delete_rest::js_object_delete_field_value(
                crate::value::js_nanbox_pointer(other as i64),
                k
            ),
            1
        );
        assert!(!crate::object::overflow::has_overflow(other), "rolled back");
        assert_ne!(object_shape_stamp(other), before);
        assert_eq!(own_keys(other), ["dcomp_a", "dcomp_b"]);
    }
}

/// An old receiver whose moved values are young: the move re-records them
/// (the remembered set is page granular and the slot a value moves to may
/// sit on another page than the one it left). The body runs on its own
/// thread: it clears that thread's remembered set, which must not drop the
/// young edges other tests recorded on theirs.
#[test]
fn an_old_receiver_re_remembers_the_moved_young_values() {
    let _global = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| unsafe { old_receiver_body() })
        .join()
        .expect("the old-receiver body passes");
}

unsafe fn old_receiver_body() {
    {
        let names = ["dold_a", "dold_b", "dold_c", "dold_d"];
        // Edge first, from a young sibling: the old receiver's delete mints nothing.
        {
            let _no_move = crate::gc::GcSuppressScope::new();
            let young = object_with(&names, |_| str_value("young sibling"));
            assert!(step(young, "dold_a"));
        }
        let _ = crate::gc::gc_collect_minor();
        let _no_move = crate::gc::GcSuppressScope::new();
        let header_size = std::mem::size_of::<ObjectHeader>();
        let obj =
            crate::arena::arena_alloc_gc_old(header_size + 4 * 8, 8, crate::gc::GC_TYPE_OBJECT)
                as *mut ObjectHeader;
        (*obj).class_id = 0;
        (*obj).parent_class_id = 0;
        (*obj).meta = std::ptr::null_mut();
        let fields = (obj as *mut u8).add(header_size) as *mut u64;
        for i in 0..4 {
            // GC_STORE_AUDIT(INIT): fresh unpublished storage, pointer-free.
            std::ptr::write(fields.add(i), crate::value::TAG_UNDEFINED);
        }
        crate::gc::layout_init_pointer_free(obj as *mut u8);
        birth_publish_object_shape(obj, 4);
        for (i, name) in names.iter().enumerate() {
            crate::object::js_object_set_field_by_name(
                obj,
                key(name),
                str_value(&format!("young {i}")),
            );
        }
        assert!(
            !crate::arena::pointer_in_nursery(obj as usize),
            "premise: old"
        );
        assert!(crate::arena::pointer_in_nursery(
            crate::value::JSValue::from_bits(*fields.add(1)).as_string_ptr() as usize
        ));
        crate::gc::remembered_set_clear();
        // The owner-form set is cleared above; the per-slot bits are not
        // (`remembered_set_clear`), so drop this object's own.
        crate::arena::remembered_range_clear(fields as usize, 4 * 8);
        assert!(
            !crate::gc::old_slot_page_is_remembered_for_test(fields as usize),
            "premise"
        );
        assert!(step(obj, "dold_a"));
        for i in 0..3 {
            assert!(
                crate::gc::old_slot_page_is_remembered_for_test(fields.add(i) as usize),
                "moved young value at slot {i} is remembered"
            );
        }
    }
}

/// A true/false descriptor field.
fn flag(on: bool) -> f64 {
    f64::from_bits(if on {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

/// The receiver gate (`delete_last_key::admitted_receiver`) decides by the
/// receiver's kind, which a shape does not record: an arguments object's
/// delete belongs to its exotic `[[Delete]]` (mapped parameters), so it keeps
/// the full path even when its key list alone would pass the step.
#[test]
fn an_exotic_receiver_with_an_admissible_shape_declines() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = object_with(&["dkind_a", "dkind_b", "dkind_c"], |i| i as f64 + 1.0);
        let record = shape_record_for_word(object_shape_stamp(obj)).expect("a shaped receiver");
        assert!(
            step_key_count(&*record.0.as_ptr()).is_some(),
            "premise: the shape alone passes the step"
        );
        (*crate::object::gc_header_for(obj))._reserved |= crate::gc::OBJ_FLAG_ARGUMENTS;
        let before = object_shape_stamp(obj);
        assert!(!step(obj, "dkind_a"), "the receiver gate refuses it");
        assert_eq!(object_shape_stamp(obj), before, "nothing changed");
    }
}

/// The step reads the attributes off the SHAPE (`summary`), the authority
/// its mint relies on when it publishes S' with default attributes; the
/// header descriptor bit is a mirror that a constructor's literal
/// `Object.defineProperty(this, ..)` fill leaves clear
/// (`layout_desc::family_define_own`). An attributed key list is not step
/// admissible however the rest of it looks.
#[test]
fn an_attributed_shape_is_not_step_admissible() {
    let _global = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = object_with(&["dattr_a", "dattr_b", "dattr_c"], |i| i as f64 + 1.0);
        let desc = object_with(&["configurable"], |_| flag(false));
        crate::object::js_object_define_property(
            crate::value::js_nanbox_pointer(obj as i64),
            str_value("dattr_b"),
            crate::value::js_nanbox_pointer(desc as i64),
        );
        let record = shape_record_for_word(object_shape_stamp(obj)).expect("a shaped receiver");
        let r = &*record.0.as_ptr();
        assert_ne!(
            r.summary() & crate::object::key_attrs::SUMMARY_NON_CONFIGURABLE,
            0,
            "premise: the shape carries the attribute"
        );
        assert_eq!(
            (
                r.logical_key_count,
                r.live_inline_slot_count,
                r.position_bound_raw(),
                r.hole_count
            ),
            (3, 3, 3, 0),
            "premise: positional, inline, hole free"
        );
        assert_eq!(step_key_count(r), None);
        assert!(!step(obj, "dattr_a"));
        assert_eq!(
            crate::object::js_object_delete_field(obj, key("dattr_b")),
            0,
            "a non-configurable key stays"
        );
    }
}
