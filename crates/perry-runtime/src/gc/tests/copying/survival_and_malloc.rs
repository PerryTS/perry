use super::*;

#[test]
fn test_copying_minor_resets_eden_wholesale() {
    let _guard = CopyingNurseryTestGuard::new(1);
    for _ in 0..128 {
        let _ = young_leaf();
    }
    let live = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live));

    let _ = gc_collect_minor();
    let snapshot = crate::arena::arena_telemetry_snapshot();
    let live_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;

    assert_eq!(snapshot.arena.in_use_bytes, 0);
    assert!(crate::arena::pointer_in_nursery(live_after));
}

// Regression (2026-07 GC audit, old→malloc hole): minors sweep the malloc
// registry, old parents are black leaves, and the barrier must remember old→malloc
// edges too, not only old→NURSERY: a malloc-GC child (RegExp, hook-mode Promise,
// Symbol, large-capture closure) whose sole referrer is a clean old parent would be
// freed while live on the next MallocCount/ArenaBytes minor.
#[test]
fn test_copying_minor_old_to_malloc_child_survives_sweep() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();

    let malloc_child = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(malloc_child);
    }
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    // The sweep of malloc objects is a full collection: the old parent needs a root.
    js_shadow_slot_set(0, ptr_bits(old_arr as usize));
    let dead_twin = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(dead_twin);
    }
    let cycles = gc_collection_count();
    unsafe {
        *elements = ptr_bits(malloc_child as usize);
    }
    js_write_barrier_slot(
        ptr_bits(old_arr as usize),
        elements as u64,
        ptr_bits(malloc_child as usize),
    );
    assert!(
        crate::pheap::remset_len() > 0,
        "old→malloc store must dirty the remembered page"
    );

    trigger_guard.make_malloc_sweep_due();
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::ArenaBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });

    assert!(gc_collection_count() > cycles, "a collection ran");
    assert!(
        !malloc_user_ptr_tracked(dead_twin),
        "the collection swept the malloc objects"
    );
    assert!(
        malloc_user_ptr_tracked(malloc_child),
        "malloc child referenced only by a clean old parent must survive \
         the minor malloc sweep via the remembered old→malloc edge"
    );
}

// Same hole, scenario B: the nursery GRANDCHILD behind an unmarked malloc
// parent needs no malloc sweep to die — the malloc parent was never marked
// in a minor, so its nursery child was unmarked and the nursery reset freed
// it on the very next minor.
#[test]
fn test_copying_minor_old_to_malloc_nursery_grandchild_survives() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();

    let grandchild = young_leaf();
    let malloc_child = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>() + 8,
        GC_TYPE_CLOSURE,
    );
    let capture_slot =
        unsafe { init_test_closure_with_one_capture(malloc_child, ptr_bits(grandchild)) };
    let (old_arr, elements) = unsafe { alloc_old_test_array(1) };
    // The sweep of malloc objects is a full collection: the old parent needs a root.
    js_shadow_slot_set(0, ptr_bits(old_arr as usize));
    let dead_twin = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(dead_twin);
    }
    let cycles = gc_collection_count();
    unsafe {
        *elements = ptr_bits(malloc_child as usize);
    }
    js_write_barrier_slot(
        ptr_bits(old_arr as usize),
        elements as u64,
        ptr_bits(malloc_child as usize),
    );

    trigger_guard.make_malloc_sweep_due();
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::ArenaBytes,
        steps_before: Some(GcStepSnapshot::current()),
    });

    assert!(gc_collection_count() > cycles, "a collection ran");
    assert!(
        !malloc_user_ptr_tracked(dead_twin),
        "the collection swept the malloc objects"
    );
    assert!(
        malloc_user_ptr_tracked(malloc_child),
        "malloc parent must survive the minor via the remembered edge"
    );
    let grandchild_after = unsafe { (*capture_slot & POINTER_MASK) as usize };
    assert!(
        crate::arena::pointer_in_nursery(grandchild_after)
            || crate::arena::pointer_in_old_gen(grandchild_after),
        "nursery grandchild behind a malloc parent must be evacuated/kept, \
         not left dangling in reset from-space"
    );
}

// #6186 (2026-07-09 GC audit): Date cells are movable. The flag only gates
// old-page defrag, but any move (incl. copied-minor evacuation) runs the
// ExoticExpandoOwner hook — so a Date's `d.foo = …` expando properties must
// migrate with the cell, and the cell's `ts` must survive, exactly like the
// movable Promise precedent.
#[test]
fn test_movable_date_evacuation_migrates_expando_and_preserves_ts() {
    // Date cells are movable (#6186). Their metadata owns the property bag,
    // so evacuation must preserve both that edge and the timestamp, and
    // trace the bag's slots without an address-owned expando entry.
    assert!(
        crate::gc::gc_type_is_movable(crate::gc::GC_TYPE_DATE_CELL),
        "GC_TYPE_DATE_CELL must be movable after #6186"
    );

    let _guard = CopyingNurseryTestGuard::new(1);
    let ts = 1_234_567_890.5_f64;
    let date_addr = (crate::date_hook_slots::alloc_date_cell(ts).to_bits() & POINTER_MASK) as usize;
    assert!(crate::arena::pointer_in_nursery(date_addr));

    // A plain double: the property holder stores numbers in their canonical
    // double form, so an int32-tagged value would not read back bit-identical
    // and this test is about migration, not number canonicalization.
    let expando_val = 42.0_f64;
    crate::object::exotic_expando::test_define_exotic_property(
        date_addr,
        "tag",
        expando_val.to_bits(),
    );

    let bag_before = unsafe { crate::object::exotic_expando::property_bag(date_addr) };
    assert!(!bag_before.is_null(), "the Date owns its property holder");
    js_shadow_slot_set(0, ptr_bits(date_addr));

    let _ = gc_collect_minor();

    let new_addr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(new_addr, 0, "rooted Date must survive the copied minor");
    assert!(
        crate::gc::kept_in_place(new_addr, date_addr),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    // ts preserved through the move; still a Date at the new address.
    let moved_ts = unsafe { (*(new_addr as *const crate::date::DateCell)).ts };
    assert_eq!(moved_ts, ts, "Date ts must survive evacuation");
    assert!(crate::date::is_date_cell_addr(new_addr));

    // The Date's metadata edge and the holder's value slot both survive.
    let bag_after = unsafe { crate::object::exotic_expando::property_bag(new_addr) };
    assert!(
        crate::gc::kept_in_place(bag_before, bag_after),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        crate::object::exotic_expando::value_lookup(
            crate::object::exotic_expando::ExoticKind::Date,
            new_addr,
            "tag",
        ),
        Some(expando_val.to_bits()),
    );
}

#[test]
fn test_movable_regexp_evacuation_migrates_all_address_owned_state() {
    assert!(crate::gc::gc_type_is_movable(crate::gc::GC_TYPE_REGEXP));

    let _guard = CopyingNurseryTestGuard::new(1);
    // Builtin prototypes are born old (`gc::never_move`): an old object's
    // shape-keys edge is rewritten by the shape-table scanner, as production
    // registers it (`gc_init`).
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let re = crate::regex::test_alloc_nursery_regexp_for_move("move/source", "gi");
    let old_addr = re as usize;
    assert!(crate::arena::pointer_in_nursery(old_addr));
    // Identity is the header: the fixture registers the address nowhere.
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((old_addr) as i64)).is_some()
    );

    set_regexp_expando(old_addr, "tag", crate::value::JSValue::number(42.0));
    js_shadow_slot_set(0, ptr_bits(old_addr));

    let cycles = crate::gc::collections_run();
    let _ = gc_collect_minor();
    assert!(
        crate::gc::collections_run() > cycles,
        "test premise: a copying minor ran"
    );

    let new_addr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(new_addr, 0, "rooted RegExp must survive the copied minor");
    assert!(
        crate::gc::kept_in_place(new_addr, old_addr),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(new_addr as i64)).is_some()
    );
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((new_addr) as i64)).is_some()
    );

    // The expando owner key moves with the header (`ExoticExpandoOwner`).

    assert_eq!(
        crate::object::js_object_get_field_by_name(
            new_addr as *const crate::ObjectHeader,
            crate::string::intern_ascii_literal(b"tag")
        )
        .bits(),
        crate::value::JSValue::number(42.0).bits()
    );

    let source = crate::regex::js_regexp_get_source(new_addr as *const _);
    assert_eq!(crate::regex::string_as_str(source), r"move\/source");
    let reloaded_addr = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let flags = crate::regex::js_regexp_get_flags(reloaded_addr as *const _);
    assert_eq!(crate::regex::string_as_str(flags), "gi");
}

/// Set a user property on a RegExp through the production `[[Set]]` path, so
/// the entry is the one a program's `re.tag = v` would create.
fn set_regexp_expando(addr: usize, key: &str, value: crate::value::JSValue) {
    assert!(crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(addr as i64)).is_some());
    let key = crate::string::intern_ascii_literal(key.as_bytes());
    crate::object::js_object_set_field_by_name(
        addr as *mut crate::ObjectHeader,
        key,
        f64::from_bits(value.bits()),
    );
}

/// #9819 follow-up: `js_regexp_new` allocates the header in the NURSERY. A
/// header that dies young must lose its address-keyed state and its GC program
/// must be reclaimed by the copied minor — even though the from-space flip runs
/// no per-object finalize hooks.
///
/// #11503: RegExp has no registry or death hook of its own any more. Its only
/// address-keyed state is the user's expandos, and the dead-owner fan-out
/// (`prune_dead_exotic_expando_owners`) is what must drop a dead header's
/// entry. If it did not, a fresh cell recycled at the dead header's address
/// would read the dead RegExp's properties as its own.
#[test]
fn nursery_regexp_that_dies_young_is_finalized_by_the_copied_minor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let dead = crate::regex::test_construct_regexp_and_exec_once("b(?:c)+d-die-young", "g");
    let live = crate::regex::test_construct_regexp_and_exec_once("b(?:c)+d-stay-live", "g");
    let dead_addr = dead as usize;
    let live_addr = live as usize;
    // Premise: production construction is nursery-allocated now.
    assert!(
        crate::arena::pointer_in_nursery(dead_addr),
        "the header must be nursery-allocated"
    );
    set_regexp_expando(dead_addr, "tag", crate::value::JSValue::number(7.0));
    set_regexp_expando(live_addr, "tag", crate::value::JSValue::number(42.0));
    fn programs() -> usize {
        let mut cursor =
            crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::Address);
        let mut remaining = usize::MAX;
        let mut count = 0;
        while let Some((header, _)) = cursor.next_budgeted(&mut remaining) {
            if unsafe { (*(header as *const GcHeader)).obj_type == GC_TYPE_REGEX_PROGRAM } {
                count += 1;
            }
        }
        count
    }
    let dead_program = crate::regex::test_regexp_program_address(dead);
    let live_program = crate::regex::test_regexp_program_address(live);
    assert_ne!(
        dead_program, live_program,
        "different patterns must have distinct GC programs"
    );
    let count_before = programs();
    assert!(count_before >= 2);

    // Evict the shared-program roots so this witness isolates header lifetime.
    crate::regex::perex_cache::clear_for_tests();

    // Only `live` is rooted; `dead` is garbage.
    js_shadow_slot_set(0, ptr_bits(live_addr));
    let cycles = crate::gc::collections_run();
    let _ = gc_collect_minor();
    assert!(
        crate::gc::collections_run() > cycles,
        "test premise: a copying minor ran"
    );

    let live_new = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert_ne!(live_new, 0, "the rooted RegExp must survive");
    assert!(
        crate::gc::kept_in_place(live_new, live_addr),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(live_new as i64)).is_some()
    );
    assert!(
        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer((live_new) as i64)).is_some()
    );

    assert_eq!(
        Some(
            crate::object::js_object_get_field_by_name(
                live_new as *const crate::ObjectHeader,
                crate::string::intern_ascii_literal(b"tag")
            )
            .bits()
        ),
        Some(crate::value::JSValue::number(42.0).bits()),
        "the surviving RegExp keeps its own value, not the dead one's"
    );
    assert_eq!(
        programs(),
        count_before - 1,
        "one dead program must be reclaimed, including across relocation"
    );
    assert!(
        crate::gc::kept_in_place(
            crate::regex::test_regexp_program_address(live_new as *const _),
            live_program
        ),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(!heap_objects().contains(&dead_program));
    js_shadow_slot_set(0, 0);
}

/// A young collection that skipped the malloc sweep leaves the malloc-count
/// trigger where it was: moving it would postpone the sweep of the tracked dead
/// churn. Red control: drop the `if outcome.malloc_swept` test of
/// `gc_finish_arena_trigger_collection` (`gc/policy/rebaseline.rs`).
#[test]
fn a_young_collection_without_a_malloc_sweep_keeps_the_malloc_trigger() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _pacing = policy::force_moving_gc_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    activate_malloc_registry_for_tests();

    let churn = allocate_dead_malloc_churn_headers(48);
    let live = young_leaf();
    js_shadow_slot_set(0, string_bits(live));
    let dead = young_leaf();
    let tracked = malloc_object_count();
    let trigger = tracked + 1;
    GC_NEXT_MALLOC_TRIGGER.with(|next| next.set(trigger));

    let collections = gc_collection_count();
    {
        let _cap = policy::ScavengeNurseryCapTestGuard::due_at_bytes(1);
        assert!(gc_safepoint_moving_minor());
    }
    assert_eq!(gc_collection_count(), collections + 1);
    assert_eq!(cell_generation(live), Some(crate::pheap::Gen::Survivor));
    assert_eq!(cell_generation(dead), None);

    assert_eq!(tracked_malloc_headers_matching(&churn), churn.len());
    assert_eq!(malloc_object_count(), tracked);
    assert_eq!(GC_NEXT_MALLOC_TRIGGER.with(|next| next.get()), trigger);
}
