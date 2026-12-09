//! CLSPR4: the class store presence arm admits a compiled class function
//! object whose mint finished and nothing else, and a `delete` on its store
//! is seen by the shadow bit alone.
use super::*;
use crate::closure::ClosureHeader;

fn register(cid: u32) {
    let mut guard = crate::object::REGISTERED_CLASS_IDS.write().unwrap();
    guard
        .get_or_insert_with(crate::fast_hash::new_ptr_hash_set)
        .insert(cid);
}

/// Class `cid`'s function object, minted with a registered `name` and
/// `length`, so its store exists.
unsafe fn minted(cid: u32) -> *const ClosureHeader {
    register(cid);
    crate::object::js_register_class_name(cid, b"K".as_ptr(), 1);
    crate::object::js_register_class_length(cid, 1);
    let c = crate::object::class_value::class_value_ptr(cid) as *const ClosureHeader;
    assert!(!crate::closure::props::own_store_in(c as usize).0.is_null());
    c
}

unsafe fn shadowed(c: *const ClosureHeader) -> bool {
    let bag = crate::closure::props::own_store_in(c as usize).0;
    (*bag).parent_class_id & crate::object::overflow::SHADOW_BIT != 0
}

#[test]
fn a_compiled_class_whose_mint_finished_is_admitted() {
    unsafe {
        let c = minted(0x6E31);
        assert_eq!(class_store_closure(c), Some(c));
    }
}

/// A runtime-native, synthetic or builtin class id (its statics may live in
/// the native tables) keeps the complete operation, even with a store.
#[test]
fn a_native_class_is_left_to_the_complete_operation() {
    for cid in [0x7FFF_FFFD, 0xC000_7D01, 0xFFFF_7D01] {
        unsafe {
            let c = minted(cid);
            assert_eq!(class_store_closure(c), None, "{cid:#x}");
        }
    }
}

/// While its mint runs, a class function object's parent capture is still
/// `undefined`: its [[Prototype]] is not resolved, so the arm declines.
#[test]
fn a_class_during_its_mint_is_left_to_the_complete_operation() {
    unsafe {
        let c = minted(0x6E32);
        let slot = crate::closure::closure_capture_slots_mut(c as *mut ClosureHeader)
            .add(crate::codegen_abi::CLASS_CONSTRUCTOR_PARENT_CAPTURE);
        let parent = *slot;
        assert_ne!(parent, crate::value::TAG_UNDEFINED, "the mint resolved it");
        *slot = crate::value::TAG_UNDEFINED;
        let admitted = class_store_closure(c);
        *slot = parent;
        assert_eq!(admitted, None);
        assert_eq!(class_store_closure(c), Some(c));
    }
}

/// `delete` of a present store key (a static, the intrinsic `name`)
/// establishes the overflow: the shadow bit, never cleared, is what
/// `class_has_own` reads, so no unshadowed record lists a hole.
#[test]
fn a_delete_on_the_class_store_shadows_it() {
    unsafe {
        let c = minted(0x6E33);
        let ptr = c as usize;
        crate::closure::props::bag_define_value(ptr, "s", 1.0);
        assert!(!shadowed(c), "key adds keep the record");
        assert!(crate::closure::props::bag_remove(ptr, "s"));
        assert!(shadowed(c), "delete s");
        let c = minted(0x6E34);
        assert!(!shadowed(c));
        assert!(crate::closure::props::bag_remove(c as usize, "name"));
        assert!(shadowed(c), "delete name");
    }
}

unsafe fn key(k: &str) -> (u64, u64) {
    let hash = crate::object::key_bytes_hash(k.as_ptr(), k.len());
    let a = crate::string::js_string_pool_atom(k.as_ptr(), k.len() as u32, hash, 0);
    (STRING_TAG | a as u64, hash)
}

unsafe fn has_own(c: *const ClosureHeader, k: &str) -> Result<bool, ()> {
    let (bits, hash) = key(k);
    class_has_own(super::super::super::ordinary_dir_addr(), c, bits, hash)
}

/// A miss in an unshadowed class store: `name` (never registered) is
/// absent, as main answers; a `length` never registered is left to the
/// complete operation (main answers it from the registry). Codegen registers
/// every compiled class's length and the mint puts `prototype` in the store,
/// so no program reaches the `length` / `prototype` miss.
#[test]
fn a_class_store_miss_answers_by_its_key() {
    unsafe {
        let named = 0x6E35;
        register(named);
        crate::object::js_register_class_name(named, b"K".as_ptr(), 1);
        let c = crate::object::class_value::class_value_ptr(named) as *const ClosureHeader;
        assert_eq!(has_own(c, "name"), Ok(true));
        assert_eq!(has_own(c, "length"), Err(()), "length never registered");
        assert_eq!(has_own(c, "prototype"), Ok(true), "born at the mint");
        assert_eq!(has_own(c, "zz"), Ok(false));
        let sized = 0x6E36;
        register(sized);
        crate::object::js_register_class_length(sized, 2);
        let c = crate::object::class_value::class_value_ptr(sized) as *const ClosureHeader;
        assert_eq!(has_own(c, "length"), Ok(true));
        assert_eq!(has_own(c, "name"), Ok(false), "name never registered");
    }
}
