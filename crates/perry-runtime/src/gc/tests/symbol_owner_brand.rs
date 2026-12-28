//! Symbol brands follow the owned GC header without address registration.
use super::super::*;
use super::support::*;
#[cfg(target_pointer_width = "64")]
#[test]
fn symbol_brand_moves_with_its_owner() {
    check_brand();
}
#[cfg(target_pointer_width = "64")]
fn check_brand() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _no_stack = ConservativeScanDisabledGuard::new();
    let owner = unsafe { crate::symbol::alloc_symbol(std::ptr::null_mut(), false) } as usize;
    assert!(crate::symbol::is_registered_symbol(owner));
    js_shadow_slot_set(0, ptr_bits(owner));
    let _ = gc_collect_minor();
    let kept = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(kept, owner),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::symbol::is_registered_symbol(kept),
        "a living symbol keeps its brand through a collection"
    );
    // The brand is the cell's own header, so it ends with the cell: nothing
    // names the owner now, and a full collection frees it.
    js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    assert!(
        crate::gc::cell_generation(owner).is_none(),
        "premise: the full collection freed the symbol nothing names"
    );
    assert!(
        !crate::symbol::is_registered_symbol(owner),
        "a freed symbol cell still answers as a symbol"
    );
    // A cell of another kind does not inherit the brand, at the freed address
    // or elsewhere, even when its payload starts with the symbol magic.
    let size = std::mem::size_of::<crate::symbol::SymbolHeader>();
    let mut reused = false;
    for _ in 0..4096 {
        let cell = crate::arena::arena_alloc_gc(size, 8, GC_TYPE_OBJECT) as usize;
        unsafe {
            std::ptr::write_bytes(cell as *mut u8, 0, size);
            *(cell as *mut u32) = crate::symbol::SYMBOL_MAGIC;
        }
        assert!(
            !crate::symbol::is_registered_symbol(cell),
            "a cell of another kind answers as a symbol (the freed symbol's address: {})",
            cell == owner
        );
        if cell == owner {
            reused = true;
            break;
        }
    }
    eprintln!("symbol_owner_brand: freed address handed out again: {reused}");
    let ordinary = crate::object::js_object_alloc(0, 0);
    assert!(!crate::symbol::is_registered_symbol(ordinary as usize));
    assert!(!crate::symbol::is_registered_symbol(0x7000_0000_0000_0000));
    assert!(crate::symbol::is_registered_symbol(
        crate::symbol::well_known_symbol("iterator") as usize
    ));
}
#[test]
fn a_weak_symbol_has_no_address_registry_to_keep_it_alive() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::weakref::test_support::clear_weak_holders();
    let owner = unsafe { crate::symbol::alloc_symbol(std::ptr::null_mut(), false) };
    let reference = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(owner as usize)));
    js_shadow_slot_set(0, ptr_bits(reference as usize));
    let _ = gc_collect_minor();
    assert_eq!(
        crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(0))).to_bits(),
        crate::value::TAG_UNDEFINED
    );
}

#[test]
fn symbol_brand_rejects_matching_bytes_inside_another_allocation() {
    check_interior_brand();
}

fn check_interior_brand() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let (owner, fields) = unsafe { alloc_nursery_test_object(8) };
    js_shadow_slot_set(0, ptr_bits(owner as usize));
    let prefix = fields.cast::<GcHeader>();
    let fake = unsafe { fields.add(1).cast::<crate::symbol::SymbolHeader>() };
    unsafe {
        std::ptr::write(
            prefix,
            GcHeader {
                obj_type: GC_TYPE_SYMBOL,
                gc_flags: GC_FLAG_ARENA,
                _reserved: 0,
                size: (GC_HEADER_SIZE + std::mem::size_of::<crate::symbol::SymbolHeader>()) as u32,
            },
        );
        std::ptr::write(
            fake,
            crate::symbol::SymbolHeader {
                magic: crate::symbol::SYMBOL_MAGIC,
                registered: 0,
                description: std::ptr::null_mut(),
                id: 73,
            },
        );
    }
    assert!(
        !crate::symbol::is_registered_symbol(fake as usize),
        "payload bytes cannot create a Symbol allocation identity",
    );
}
