//! DYNP2 step 2 (a): `%Object.prototype%` has its node before a
//! realm-default node links to it, and `ChainDesc::store_clear` follows every
//! entry kind on the chain, on real objects.
use super::*;
use crate::value::{TAG_FALSE, TAG_TRUE};

fn on_a_fresh_thread(body: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .expect("spawn store-clear test thread")
        .join()
        .expect("store-clear test thread panicked");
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

unsafe fn delete(obj: usize, key: &str) {
    crate::object::js_object_delete_field(
        obj as *mut ObjectHeader,
        (atom(key) & POINTER_MASK) as *const crate::StringHeader,
    );
}

/// `obj`'s desc: (boundary is null, store_clear), or None without a node.
unsafe fn clear(obj: usize) -> Option<(bool, bool)> {
    let d = desc_of(obj as *const ObjectHeader);
    (!d.is_null()).then(|| ((*d).boundary.is_null(), (*d).store_clear))
}

fn object_prototype_addr() -> usize {
    crate::object::OBJECT_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Acquire) as usize
}

/// A program that never named `Object` marks a literal as a prototype: the
/// complete `%Object.prototype%` is built first and the new node links under
/// its node, so the desc is complete (boundary null) and store-clear.
#[test]
fn a_realm_default_node_links_under_the_built_object_prototype() {
    on_a_fresh_thread(|| unsafe {
        assert_eq!(
            crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire),
            0,
            "the test thread starts without %Object%"
        );
        let g = crate::object::js_object_alloc(0, 2) as usize;
        set(g, "pa", 1.0);
        set(g, "pb", 2.0);
        let p = create(g);
        set(p, "pp", 3.0);
        let o = create(p);
        set(o, "a", 1.0);
        assert_ne!(
            crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire),
            0,
            "the first realm-default mark builds %Object%"
        );
        let op = object_prototype_addr();
        assert_eq!(
            clear(op),
            Some((true, true)),
            "%Object.prototype%: its __proto__ accessor alone keeps the bit"
        );
        assert_eq!(clear(g), Some((true, true)), "g links under its node");
        assert_eq!(clear(p), Some((true, true)), "p is complete below g");
    });
}

/// Each entry kind on an ancestor: an accessor or non-writable data clears
/// the bit on the holder and every node below it; a frozen holder too; the
/// `writable: true` sets it again; a delete never sets it on an exotic node.
#[test]
fn store_clear_follows_each_entry_kind_on_the_chain() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 2) as usize;
        set(g, "k", 1.0);
        let p = create(g);
        set(p, "pp", 1.0);
        let o = create(p);
        set(o, "a", 1.0);
        assert_eq!(clear(p), Some((true, true)), "plain data");
        crate::object::js_object_define_setter(boxed(g), f64::from_bits(atom("s")), a_function());
        assert_eq!(clear(g), Some((true, false)), "an accessor on g");
        assert_eq!(
            clear(p),
            Some((true, false)),
            "below an accessor (parent bit)"
        );
        // A delete leaves `g` off an exact own list (exotic): the bit is
        // never set on a chain with a boundary; the walk answers there.
        delete(g, "s");
        assert!(
            !clear(p).unwrap().1 || clear(p).unwrap().0,
            "the accessor deleted"
        );
        assert!(!clear(g).unwrap().1 || clear(g).unwrap().0);
        // Data attributes and freezing, on a fresh chain.
        let g = crate::object::js_object_alloc(0, 2) as usize;
        set(g, "k", 1.0);
        let p = create(g);
        set(p, "pp", 1.0);
        let o = create(p);
        set(o, "a", 1.0);
        assert_eq!(clear(p), Some((true, true)), "plain data");
        define_data(g, "k", 1.0, false);
        assert_eq!(clear(p), Some((true, false)), "non-writable data on g");
        define_data(g, "k", 1.0, true);
        assert_eq!(clear(p), Some((true, true)), "writable again");
        crate::object::js_object_freeze(boxed(g));
        assert_eq!(clear(p), Some((true, false)), "a frozen holder");
    });
}

/// `%Object.prototype%` is add-locked in a compiled program (DEC 250): a
/// setter defined on it throws and leaves the intrinsic, every realm-default
/// chain below it and the realm-default store answer store-clear.
#[test]
fn a_refused_setter_on_object_prototype_keeps_every_chain_clear() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let g = crate::object::js_object_alloc(0, 2) as usize;
        set(g, "k", 1.0);
        let p = create(g);
        set(p, "pp", 1.0);
        let o = create(p);
        set(o, "a", 1.0);
        let op = object_prototype_addr();
        assert_eq!(clear(p), Some((true, true)));
        assert_eq!(clear(op), Some((true, true)), "the sealed intrinsic");
        assert!(!crate::object::descriptor_state::object_proto_may_intercept_any());
        let thrown = crate::exception::catch_js_throw(|| {
            crate::object::js_object_define_setter(
                boxed(op),
                f64::from_bits(atom("c")),
                a_function(),
            );
        });
        assert!(thrown.is_err(), "the add is refused");
        assert_eq!(clear(op), Some((true, true)), "nothing was added");
        assert_eq!(clear(p), Some((true, true)), "two levels below it");
        assert!(!crate::object::descriptor_state::object_proto_may_intercept_any());
    });
}

/// R-OP-STANDIN's invalidation: a write that adds a key to the sealed
/// `%Object.prototype%` (here a runtime definition after its seal, the one
/// writer DEC 250 leaves) shadows its slot word, so the realm-default store
/// answer reads the intrinsic's desc again instead of the word: a setter and
/// a non-writable key on it intercept the add on a realm-default receiver.
#[test]
fn a_definition_on_the_sealed_object_prototype_ends_the_slot_word_answer() {
    on_a_fresh_thread(|| unsafe {
        let _ = crate::object::js_get_global_this();
        let o = crate::object::js_object_alloc(0, 4) as usize;
        set(o, "a", 1.0);
        let op = object_prototype_addr();
        let word = || (*(op as *const ObjectHeader)).parent_class_id;
        assert!(crate::codegen_abi::is_unshadowed_record_word(word()));
        assert!(!crate::object::descriptor_state::object_proto_may_intercept_any());
        crate::object::own_override::as_builtin_definition(|| {
            crate::object::js_object_define_setter(
                boxed(op),
                f64::from_bits(atom("c")),
                a_function(),
            );
        });
        assert!(
            !crate::codegen_abi::is_unshadowed_record_word(word()),
            "the add shadows the word"
        );
        assert_eq!(
            clear(op).map(|(_, store_clear)| store_clear),
            Some(false),
            "the setter is in its desc"
        );
        assert!(
            crate::object::descriptor_state::object_proto_may_intercept_any(),
            "the shadowed word asks the intrinsic"
        );
        crate::object::own_override::as_builtin_definition(|| define_data(op, "k", 1.0, false));
        // `[[Set]]` refuses the add (a TypeError from this strict entry).
        let _ = crate::exception::catch_js_throw(|| set(o, "k", 5.0));
        let has = |key: &str| {
            crate::object::js_object_has_own(boxed(o), f64::from_bits(atom(key))).to_bits()
                == TAG_TRUE
        };
        assert!(!has("k"), "the non-writable key refuses the add");
        set(o, "b", 2.0);
        assert!(has("b"), "a key it does not hold is still added");
    });
}
