//! STORECD (DYNP step 3): the store answer a prototype's desc gives for a
//! key its receiver does not own, on real objects: each attribute kind, the
//! republication after `defineProperty` and `Object.freeze` on an ancestor,
//! a hole at the holder, a boundary.
use super::*;
use crate::value::{TAG_FALSE, TAG_TRUE};

fn on_a_fresh_thread(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .expect("spawn store-desc test thread")
        .join()
        .expect("store-desc test thread panicked");
}

unsafe fn atom(key: &str) -> u64 {
    let hash = crate::object::key_bytes_hash(key.as_ptr(), key.len());
    let a = crate::string::js_string_pool_atom(key.as_ptr(), key.len() as u32, hash, 0);
    STRING_TAG | a as u64
}

unsafe fn set(obj: usize, key: &str, value: f64) {
    crate::object::js_object_set_field_by_name(
        obj as *mut ObjectHeader,
        (atom(key) & POINTER_MASK) as *const crate::StringHeader,
        value,
    );
}

unsafe fn boxed(obj: usize) -> f64 {
    f64::from_bits(POINTER_TAG | obj as u64)
}

unsafe fn create(proto: usize) -> usize {
    (crate::object::js_object_create(boxed(proto)).to_bits() & POINTER_MASK) as usize
}

unsafe fn a_function() -> f64 {
    let name = "Object";
    crate::object::js_get_global_this_builtin_value(name.as_ptr(), name.len())
}

/// `Object.defineProperty(obj, key, {value, writable, configurable: true})`.
unsafe fn define_data(obj: usize, key: &str, value: f64, writable: bool) {
    let bag = crate::object::js_object_alloc(0, 4) as usize;
    let b = |v: bool| f64::from_bits(if v { TAG_TRUE } else { TAG_FALSE });
    set(bag, "value", value);
    set(bag, "writable", b(writable));
    set(bag, "enumerable", b(true));
    set(bag, "configurable", b(true));
    crate::object::js_object_define_property(boxed(obj), f64::from_bits(atom(key)), boxed(bag));
}

/// The store answer for `receiver.key = v`.
unsafe fn answer(receiver: usize, key: &str) -> Option<StoreAnswer> {
    let bits = atom(key);
    let hash = crate::string::property_atom_hash((bits & POINTER_MASK) as *const _);
    inherited_store_answer(
        super::super::test_dir(),
        POINTER_TAG | receiver as u64,
        bits,
        hash,
    )
}

#[test]
fn an_entry_stays_32_bytes() {
    assert_eq!(std::mem::size_of::<cd::ChainEntry>(), 32);
}

#[test]
fn the_store_byte_follows_the_entry_attributes() {
    use crate::object::key_attrs::{
        ENTRY_ACCESSOR, ENTRY_HAS_SET, ENTRY_NON_WRITABLE, ENTRY_PRIVATE,
    };
    assert_eq!(store_byte(0, false), cd::store::ADD);
    assert_eq!(
        store_byte(0, true),
        cd::store::WALK,
        "frozen, not re-attributed"
    );
    assert_eq!(store_byte(ENTRY_NON_WRITABLE, false), cd::store::REJECT);
    assert_eq!(store_byte(ENTRY_NON_WRITABLE, true), cd::store::REJECT);
    assert_eq!(
        store_byte(ENTRY_ACCESSOR | ENTRY_HAS_SET, false),
        cd::store::PAIR
    );
    assert_eq!(store_byte(ENTRY_PRIVATE, false), cd::store::WALK);
    assert_eq!(cd::store::WALK, 0, "zero is the conservative answer");
}

/// Three levels: a setter, a getter-only accessor and a non-writable data
/// key on the grandparent, plain data on the parent; the receiver's own miss
/// takes one lookup in the parent's desc.
#[test]
fn the_desc_answers_setter_reject_and_add() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 4) as usize;
        set(g, "gp", 1.0);
        crate::object::js_object_define_setter(boxed(g), f64::from_bits(atom("s")), a_function());
        crate::object::js_object_define_getter(boxed(g), f64::from_bits(atom("ro")), a_function());
        define_data(g, "nw", 2.0, false);
        let p = create(g);
        set(p, "pp", 3.0);
        let o = create(p);
        set(o, "own", 4.0);
        assert!(
            !desc_of(p as *const ObjectHeader).is_null(),
            "the parent has no desc"
        );
        assert!(
            matches!(answer(o, "s"), Some(StoreAnswer::Setter(_))),
            "s: {:?}",
            answer(o, "s")
        );
        assert_eq!(answer(o, "ro"), Some(StoreAnswer::Reject));
        assert_eq!(answer(o, "nw"), Some(StoreAnswer::Reject));
        assert_eq!(answer(o, "pp"), Some(StoreAnswer::Add), "a shadowing add");
        assert_eq!(answer(o, "gp"), Some(StoreAnswer::Add));
        assert_eq!(
            answer(o, "zz"),
            Some(StoreAnswer::Add),
            "absent to the null link"
        );
        assert_eq!(answer(o, "own"), None, "an own key is not the desc's");
        // A data key the parent owns wins over the grandparent's setter of
        // the same name (a define: `[[Set]]` would call that setter).
        define_data(p, "s", 5.0, true);
        assert_eq!(answer(o, "s"), Some(StoreAnswer::Add));
    });
}

/// `defineProperty(writable: false)` on a marked ancestor republishes the
/// desc of the ancestor and its descendants with the rejection in it;
/// `writable: true` again turns it back into an add.
#[test]
fn define_property_on_an_ancestor_republishes_the_store_byte() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 2) as usize;
        set(g, "k", 1.0);
        let p = create(g);
        set(p, "pp", 1.0);
        let o = create(p);
        set(o, "a", 1.0);
        assert_eq!(answer(o, "k"), Some(StoreAnswer::Add));
        define_data(g, "k", 1.0, false);
        assert_eq!(
            answer(o, "k"),
            Some(StoreAnswer::Reject),
            "writable:false not republished"
        );
        define_data(g, "k", 1.0, true);
        assert_eq!(
            answer(o, "k"),
            Some(StoreAnswer::Add),
            "writable:true not republished"
        );
        crate::object::js_object_define_setter(boxed(g), f64::from_bits(atom("k")), a_function());
        assert!(
            matches!(answer(o, "k"), Some(StoreAnswer::Setter(_))),
            "a new setter"
        );
    });
}

/// `Object.freeze` of a marked prototype: its data keys reject a store on
/// a descendant (or the walk answers); keys it does not hold still add.
#[test]
fn freezing_a_marked_prototype_flips_its_data_keys() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 2) as usize;
        set(g, "k", 1.0);
        let p = create(g);
        set(p, "pp", 1.0);
        let o = create(p);
        set(o, "a", 1.0);
        assert_eq!(answer(o, "k"), Some(StoreAnswer::Add));
        crate::object::js_object_freeze(boxed(g));
        let a = answer(o, "k");
        assert!(
            matches!(
                a,
                Some(StoreAnswer::Reject) | Some(StoreAnswer::Walk(_)) | None
            ),
            "a frozen holder's data key answered {a:?}"
        );
        assert_eq!(answer(o, "zz"), Some(StoreAnswer::Add));
    });
}

/// A key deleted from the parent's literal layout leaves a hole: the answer
/// walks from the holder (whose walk reaches the grandparent's setter), never
/// an add at the hole.
#[test]
fn a_hole_at_the_holder_walks() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 2) as usize;
        crate::object::js_object_define_setter(boxed(g), f64::from_bits(atom("k")), a_function());
        let p = create(g);
        set(p, "a", 1.0);
        // A define: `[[Set]]` would call the grandparent's setter.
        define_data(p, "k", 2.0, true);
        set(p, "b", 3.0);
        let o = create(p);
        set(o, "x", 1.0);
        assert_eq!(answer(o, "k"), Some(StoreAnswer::Add));
        crate::object::js_object_delete_field(
            p as *mut ObjectHeader,
            (atom("k") & POINTER_MASK) as *const crate::StringHeader,
        );
        let a = answer(o, "k");
        assert!(
            matches!(
                a,
                Some(StoreAnswer::Setter(_)) | Some(StoreAnswer::Walk(_)) | None
            ),
            "the deleted key answered {a:?}"
        );
    });
}

/// A Proxy in the chain is a boundary: a miss below it walks from it.
#[test]
fn a_miss_below_a_boundary_walks() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let t = crate::object::js_object_alloc(0, 1) as usize;
        let h = crate::object::js_object_alloc(0, 1) as usize;
        let px = crate::proxy::js_proxy_new(boxed(t), boxed(h));
        let m = (crate::object::js_object_create(px).to_bits() & POINTER_MASK) as usize;
        set(m, "mm", 1.0);
        let o = create(m);
        set(o, "a", 1.0);
        let a = answer(o, "zz");
        assert!(
            matches!(a, Some(StoreAnswer::Walk(_)) | None),
            "a miss past a Proxy answered {a:?}"
        );
        assert_eq!(answer(o, "mm"), Some(StoreAnswer::Add));
    });
}

/// A prototype holder whose data keys are stored past its inline slots
/// (`SPILL_LOAD` in the desc entry's load word): the store answer and the
/// read leaf take its value from the spill, never as an inline slot number.
#[test]
fn a_spilled_holder_slot_answers_store_and_read() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 2) as usize;
        let names: Vec<String> = (0..40).map(|i| format!("sp{i}")).collect();
        for (i, n) in names.iter().enumerate() {
            set(g, n, i as f64 + 0.5);
        }
        define_data(g, "sp37", 37.5, false);
        // Reads of the holder derive its key index (the spilled keys then
        // carry their spill field index).
        for _ in 0..8 {
            for n in &names {
                let k = (atom(n) & POINTER_MASK) as *const crate::StringHeader;
                crate::object::js_object_get_field_by_name(g as *const ObjectHeader, k);
            }
        }
        let p = create(g);
        let o = create(p);
        set(o, "x", 1.0);
        assert!(!desc_of(p as *const ObjectHeader).is_null());
        for round in 0..3 {
            for (i, n) in names.iter().enumerate() {
                let k = (atom(n) & POINTER_MASK) as *const crate::StringHeader;
                let v = crate::object::js_object_get_field_by_name(o as *const ObjectHeader, k);
                assert_eq!(
                    f64::from_bits(v.bits()),
                    i as f64 + 0.5,
                    "round {round}: read {n} through two hops"
                );
                let want = if i == 37 {
                    Some(StoreAnswer::Reject)
                } else {
                    Some(StoreAnswer::Add)
                };
                assert_eq!(answer(o, n), want, "round {round}: store {n}");
            }
        }
    });
}

#[test]
#[cfg(not(target_family = "wasm"))]
fn family_absence_requests_chain_resolution() {
    use crate::object::layout_desc;
    on_a_fresh_thread(|| unsafe {
        crate::gc::initialize_runtime_fixture();
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let desc = layout_desc::image_layouts()
            .find(|&d| (*d).class_id == 60895)
            .expect("CLASS_HOLEY test family");
        let o = layout_desc::perry_alloc_layout(desc);
        assert!(layout_desc::is_family_object(o));
        let word = (*o).parent_class_id;
        let key = atom("outside_family");
        let hash = crate::string::property_atom_hash((key & POINTER_MASK) as *const _);
        let dir = super::super::test_dir();
        let receiver = boxed(o as usize).to_bits();
        assert_eq!(perry_probe_set(dir, receiver, key, hash, 7.0), 2);
        assert_eq!((*o).parent_class_id, word);
        assert!(!crate::object::overflow::has_overflow(o));
        assert_eq!(perry_store_or_put(dir, receiver, key, hash, 7.0, 1), 7.0);
        assert!(crate::object::overflow::has_overflow(o));
        assert_eq!(
            (*o).parent_class_id,
            word | crate::object::overflow::SHADOW_BIT
        );
    });
}

#[test]
fn live_class_pair_and_first_overflow_republish() {
    use crate::object::{accessor_pair, overflow};
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let _no_move = crate::gc::GcSuppressScope::new();
        let g = crate::object::js_object_alloc(0, 4);
        let key = atom("setter");
        let setter = a_function();
        crate::object::js_object_define_setter(boxed(g as usize), f64::from_bits(key), setter);
        (*g).parent_class_id |= overflow::SHADOW_BIT;
        let p = create(g as usize);
        let o = create(p);
        assert!(!overflow::has_overflow(g));
        assert_eq!(
            answer(o, "setter"),
            Some(StoreAnswer::Setter(setter.to_bits()))
        );
        let mut acc = accessor_pair::own_accessor(g as usize, b"setter").unwrap();
        acc.raw_set = 1;
        accessor_pair::store_own_accessor_bytes(g as usize, b"setter", Some(acc));
        assert_eq!(
            answer(o, "setter"),
            Some(StoreAnswer::Setter(setter.to_bits()))
        );
        acc.set = 0;
        accessor_pair::store_own_accessor_bytes(g as usize, b"setter", Some(acc));
        assert_eq!(answer(o, "setter"), Some(StoreAnswer::Walk(g)));
        acc.raw_set = 0;
        accessor_pair::store_own_accessor_bytes(g as usize, b"setter", Some(acc));
        assert_eq!(answer(o, "setter"), Some(StoreAnswer::Reject));
        let word = (*g).parent_class_id;
        assert!(overflow::shadowed(g) && !overflow::has_overflow(g));
        overflow::ensure(g);
        assert!(overflow::has_overflow(g));
        assert_eq!((*g).parent_class_id, word);
        assert_eq!(answer(o, "setter"), Some(StoreAnswer::Walk(g)));
    });
}

#[test]
fn inline_and_spilled_pair_locations() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let _no_move = crate::gc::GcSuppressScope::new();
        let g = crate::object::js_object_alloc(0, 2);
        crate::object::mark_object_plain_ordinary(g);
        let setter = a_function();
        let names = ["pair_a", "pair_b", "pair_c", "pair_d", "pair_e", "pair_f"];
        for name in names {
            crate::object::js_object_define_setter(
                boxed(g as usize),
                f64::from_bits(atom(name)),
                setter,
            );
        }
        let p = create(g as usize);
        let o = create(p);
        let d = desc_of(p as *const ObjectHeader);
        assert!(!d.is_null());
        let dir = super::super::test_dir();
        let r = record_of(dir, LayoutWord((*g).parent_class_id));
        let mut inline = 0;
        for name in names {
            let key = atom(name);
            let hash = crate::string::property_atom_hash((key & POINTER_MASK) as *const _);
            let Found::Hit(e) = ChainDesc::lookup(d, key, hash) else {
                panic!("{name} absent")
            };
            let (pos, pair) = own_entry(r, key, hash).unwrap();
            assert_ne!(pair, NO_PAIR);
            assert_eq!(
                ((*e).loc, (*e).act, (*e).store),
                (pos, act::ACCESSOR, cd::store::PAIR)
            );
            if pair & PAIR_SPILLED == 0 {
                assert_eq!((*e).load, SPILL_LOAD | pair as u32);
                inline += 1;
            } else {
                assert_eq!((*e).load, NO_LOAD);
            }
            assert_eq!(
                found_pair(o as *const _, key, hash),
                index_pair_bits(g, pair)
            );
            assert_eq!(answer(o, name), Some(StoreAnswer::Setter(setter.to_bits())));
            let biased = o.wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64;
            assert_eq!(
                perry_probe_get(dir, biased, key, hash).to_bits(),
                crate::value::TAG_UNDEFINED
            );
        }
        assert!(inline > 0 && inline < names.len());
    });
}

/// The values that `p` holds past its inline slots, `names[i]` = `i + 0.5` at
/// position `first + i`: the desc's entry names each slot, and an inherited
/// read by `o` gives the value there, also after a store.
unsafe fn assert_spilled_reads(p: *mut ObjectHeader, o: usize, first: usize, names: &[&str]) {
    let dir = super::super::test_dir();
    let hash = |key: u64| crate::string::property_atom_hash((key & POINTER_MASK) as *const _);
    let read = |name: &str| {
        let biased = o.wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64;
        perry_probe_get(dir, biased, atom(name), hash(atom(name))).to_bits()
    };
    let inline = (*record_of(dir, LayoutWord((*p).parent_class_id))).live_inline_slot_count;
    for (i, name) in names.iter().enumerate() {
        let slot = (first + i) as u32;
        assert_eq!(read(name), (i as f64 + 0.5).to_bits(), "{name}");
        let Found::Hit(e) = ChainDesc::lookup(desc_of(p), atom(name), hash(atom(name))) else {
            panic!("{name} absent")
        };
        let expected = if slot < inline {
            slot
        } else {
            SPILL_LOAD | slot
        };
        assert_eq!((*e).load, expected, "{name}");
    }
    assert!((first + names.len()) as u32 > inline + 1, "two are spilled");
    let last = names[names.len() - 1];
    set(p as usize, last, 7.5);
    assert_eq!(read(last), 7.5f64.to_bits());
}

#[test]
fn spilled_data_is_read_from_its_slot() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let _no_move = crate::gc::GcSuppressScope::new();
        let p = crate::object::js_object_alloc(0, 2);
        let names = ["late_a", "late_b", "late_c", "late_d", "late_e", "late_f"];
        for (i, name) in names.iter().enumerate() {
            set(p as usize, name, i as f64 + 0.5);
        }
        let o = create(p as usize);
        assert_spilled_reads(p, o, 0, &names);
    });
}

/// A list too short for an index names no spill slot itself, the desc's entry
/// does. A builtin prototype keeps such a list when it gets a few more keys.
#[test]
fn spilled_data_of_a_short_list_has_its_slot() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let _no_move = crate::gc::GcSuppressScope::new();
        let view = crate::typedarray::js_typed_array_new(crate::typedarray::KIND_INT16 as i32, 4.0);
        let proto = crate::object::js_object_get_prototype_of(boxed(view as usize));
        let p = (proto.to_bits() & POINTER_MASK) as *mut ObjectHeader;
        let r = || record_of(super::super::test_dir(), LayoutWord((*p).parent_class_id));
        let born = (*r()).logical_key_count as usize;
        let names = ["late_a", "late_b", "late_c"];
        for (i, name) in names.iter().enumerate() {
            set(p as usize, name, i as f64 + 0.5);
        }
        let o = create(p as usize);
        assert_eq!(probe_word(r()) & !PROBE_FLAGS, 0, "the list has no index");
        assert_spilled_reads(p, o, born, &names);
    });
}
