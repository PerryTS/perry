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
