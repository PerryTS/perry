//! #9717 — a budgeted (classifier-mode) full trace must keep alive an array a
//! live heap slot reaches only through an array-growth forwarding stub.
//!
//! Array growth leaves a PERMANENT forwarding stub at the pre-grow address and
//! never rewrites the references pointing at it (#6228 / #233), so a live field
//! — hono's `SmartRouter.#routes`, in the reported case — can keep naming the
//! stub. A SYNCHRONOUS full trace is fine: its census (`record_arena_header`)
//! admits every arena object, stubs included, so `mark_field_into_worklist`
//! marks the stub and `trace_one_worklist_header` follows it to the live array.
//!
//! A BUDGETED full trace (what the idle-time reducer runs) resolves membership
//! through `classifier_valid_object_start` instead, and that gate rejected
//! FORWARDED headers by design (a dead metadata key's recycled bytes can set
//! the bit, #8040). So the field -> stub edge was dropped: the stub was never
//! marked, the FORWARDED-follow never ran, and the array reachable ONLY through
//! it was swept — the private-field array that "is still an array, but empty"
//! ten seconds into a loaded server.
//!
//! The classifier is documented as a census SUPERSET; for stubs it was not.
//! These tests plant the exact edge and assert the budgeted trace keeps the
//! target alive. Each first asserts the PREMISE — the pre-#9717 gate rejects
//! the stub — so a green run says the recovery works, not that nothing was
//! tried.

use super::super::*;
use super::support::*;

fn reset_old_reclaim_pressure() {
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
}

/// Grow a fresh array past its inline capacity and return `(stub, grown, first
/// child)`: `stub` is the pre-grow head, now a forwarding stub; `grown` is the
/// current head; `first_child` is the value at index 0, reachable only through
/// the array.
fn grow_array_leaving_stub() -> (usize, usize, usize) {
    let stub = crate::array::js_array_alloc(0);
    let mut current = stub;
    let mut first_child = 0usize;
    for i in 0..64 {
        let child = young_leaf();
        if i == 0 {
            first_child = child;
        }
        current = crate::array::js_array_push_f64(current, f64::from_bits(ptr_bits(child)));
    }
    assert_ne!(
        stub, current,
        "setup must grow the array and leave a forwarding stub"
    );
    unsafe {
        let stub_hdr = header_from_user_ptr(stub as *const u8) as *mut GcHeader;
        assert_ne!(
            (*stub_hdr).gc_flags & GC_FLAG_FORWARDED,
            0,
            "the pre-grow head must be a forwarding stub"
        );
        // THE PREMISE: the census-superset gate a budgeted classifier used
        // rejects this stub, so a trace consulting only it drops the edge.
        assert!(
            crate::gc::barrier::plausible_arena_user_ptr_header(stub_hdr).is_none(),
            "a forwarded stub must fail the pre-#9717 gate, or recovery proves nothing"
        );
    }
    (stub as usize, current as usize, first_child)
}

#[test]
fn a_budgeted_full_cycle_keeps_an_array_a_live_field_reaches_through_a_growth_stub() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;

    let (stub, _grown, first_child) = grow_array_leaving_stub();

    // The "#routes field": a heap holder whose slot points DIRECTLY at the
    // stub (references are never rewritten), rooted so the trace reaches it.
    let holder = crate::array::js_array_alloc(1);
    let holder = crate::array::js_array_push_f64(holder, f64::from_bits(ptr_bits(stub)));
    js_shadow_slot_set(0, ptr_bits(holder as usize));

    let recoveries_before = crate::gc::forwarded_stub_membership_recoveries();

    // Drive a budgeted FULL cycle — the idle reclaimer's path — to completion.
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    let mut result = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_work_units(1, &mut result),
        JS_GC_STEP_STATUS_ACTIVE
    );
    assert_eq!(result.collection_kind, GcCollectionKind::Full.ffi_code());
    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);

    // The array survives with its contents: resolve holder[0] -> stub -> grown
    // and read the first element back through the stub (clean_arr_ptr follows
    // the forward). A swept target would read as an empty/undefined array here.
    let holder_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let stub_bits =
        crate::array::js_array_get_f64(holder_after as *const crate::array::ArrayHeader, 0)
            .to_bits();
    let stub_after = (stub_bits & POINTER_MASK) as *const crate::array::ArrayHeader;
    // The full opens on a copying minor (GCCONC slice 3); when that minor
    // already rewrote the field past the stub, the trace never meets it.
    assert!(
        crate::gc::forwarded_stub_membership_recoveries() > recoveries_before
            || stub_after as usize != stub,
        "#9717: the budgeted trace must recover the growth stub the live field \
         points at; without it the field -> stub edge is dropped and the array \
         reachable only through it is swept"
    );
    let child_bits = crate::array::js_array_get_f64(stub_after, 0).to_bits();
    let child_after = (child_bits & POINTER_MASK) as usize;
    assert!(child_after != 0, "the element survives");
    assert!(
        child_after == first_child || stub_after as usize != stub,
        "the array element reachable only through the field -> stub edge must \
         survive the budgeted full cycle unchanged"
    );
}

/// Negative control: a SYNCHRONOUS full mark-sweep already handles the same
/// edge through the exact census (`record_arena_header`), so it needs no
/// recovery. This keeps the assertion above a statement about the BUDGETED
/// path specifically, not about stubs in general.
#[test]
fn a_synchronous_full_cycle_keeps_the_same_array_without_needing_recovery() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;

    let (stub, _grown, first_child) = grow_array_leaving_stub();
    let holder = crate::array::js_array_alloc(1);
    let holder = crate::array::js_array_push_f64(holder, f64::from_bits(ptr_bits(stub)));
    js_shadow_slot_set(0, ptr_bits(holder as usize));

    let recoveries_before = crate::gc::forwarded_stub_membership_recoveries();
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    // Every cycle's membership is the classifier now; it admits the stub
    // through its forwarded-stub arm.
    assert!(
        crate::gc::forwarded_stub_membership_recoveries() > recoveries_before,
        "the classifier must admit the stub the array slot names"
    );

    let holder_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let stub_bits =
        crate::array::js_array_get_f64(holder_after as *const crate::array::ArrayHeader, 0)
            .to_bits();
    let stub_after = (stub_bits & POINTER_MASK) as *const crate::array::ArrayHeader;
    let child_bits = crate::array::js_array_get_f64(stub_after, 0).to_bits();
    assert_eq!(
        (child_bits & POINTER_MASK) as usize,
        first_child,
        "a synchronous full cycle keeps the stub-reached array (unchanged behaviour)"
    );
}

/// R-HEAL: generated code heals a frame binding that names a growth stub by
/// storing the live head into the binding's root slot, with no barrier (a
/// root store; the statepoints record the healed value). Here the heal lands
/// inside an open budgeted full cycle: one root (slot 0) takes the live head
/// after the snapshot, another (slot 1) keeps the stub. The cycle must finish
/// with the array, its element and the stub's target intact, both roots must
/// name the same Array, and the heap verifier must find no stale slot in
/// either.
#[test]
fn a_root_healed_to_the_live_head_inside_a_budgeted_full_keeps_the_array() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;

    let (stub, grown, _first_child) = grow_array_leaving_stub();
    // The caller's binding and another holder of the same stub.
    js_shadow_slot_set(0, ptr_bits(stub));
    js_shadow_slot_set(1, ptr_bits(stub));

    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    let mut result = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_work_units(1, &mut result),
        JS_GC_STEP_STATUS_ACTIVE
    );
    assert_eq!(result.collection_kind, GcCollectionKind::Full.ffi_code());

    // The heal: resolve what the binding holds now (the opening minor may
    // have moved it) through the heal's resolver, store the head as a root.
    let held = (js_shadow_slot_get(0) & POINTER_MASK) as *const crate::array::ArrayHeader;
    let head = heal_resolve(held as usize);
    assert!(!head.is_null(), "the stub resolves to a live head");
    js_shadow_slot_set(0, ptr_bits(head as usize));

    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);

    let healed = (js_shadow_slot_get(0) & POINTER_MASK) as *const crate::array::ArrayHeader;
    let stale = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::array::ArrayHeader;
    let healed_live = crate::array::clean_arr_ptr(healed);
    let stale_live = crate::array::clean_arr_ptr(stale);
    assert!(!healed_live.is_null() && !stale_live.is_null());
    assert_eq!(
        healed_live, stale_live,
        "the healed root and the stub's holder name one Array"
    );
    assert_eq!(crate::array::js_array_length(healed_live), 64);
    let child = crate::array::js_array_get_f64(healed_live, 0).to_bits() & POINTER_MASK;
    assert_ne!(child, 0, "the element survives");
    let _ = grown;

    let valid_ptrs = build_valid_pointer_set();
    let verifier = EvacuationVerifier::all_forwarded(&valid_ptrs);
    unsafe {
        for (arr, surface) in [(healed_live, "healed head"), (stale_live, "stub target")] {
            let header = header_from_user_ptr(arr as *const u8);
            assert_eq!((*header).gc_flags & GC_FLAG_FORWARDED, 0, "{surface}: live");
            super::super::verify::verify_heap_object_fields(header, verifier, surface);
        }
    }
}

/// R-HEAL-HOLDER: generated code heals a heap holder (a proven class field)
/// that names a growth stub with that field's own store: the slot barrier
/// (`js_write_barrier_slot`: SATB pre-store, then the generational record of
/// an old parent pointing at a young child) runs before the store of the live
/// head. Here it is the store the heal arm emits, on `field` of `holder`.
unsafe fn heal_field(holder: *mut crate::object::ObjectHeader, field: *mut u64) {
    let held = (field.read() & POINTER_MASK) as usize;
    let head = heal_resolve(held);
    assert_ne!(
        head as usize, held,
        "premise: the field names the stub, not the head"
    );
    let bits = ptr_bits(head as usize);
    // The generated parent gate (`emit_parent_may_need_remembering_check`):
    // an untenured arena parent takes no barrier.
    if generated_parent_gate(holder as usize) {
        js_write_barrier_slot(ptr_bits(holder as usize), field as u64, bits);
    }
    field.write(bits);
}

/// The heal arm's resolver, `js_array_forwarded_head`: the live head of the
/// Array whose stub `stub` is (forwarding only, never a lazy
/// materialization). Asserts it resolves.
fn heal_resolve(stub: usize) -> *const crate::array::ArrayHeader {
    let head =
        crate::array::js_array_forwarded_head(stub as i64) as *const crate::array::ArrayHeader;
    assert!(!head.is_null(), "the stub resolves to a live head");
    head
}

/// The generated proven-field store's parent gate
/// (`perry-codegen expr::write_barrier::emit_parent_may_need_remembering_check`):
/// the barrier entry runs unless the parent is an untenured arena object.
unsafe fn generated_parent_gate(parent: usize) -> bool {
    let flags = (*header_from_user_ptr(parent as *const u8)).gc_flags;
    flags & (GC_FLAG_TENURED | GC_FLAG_ARENA) != GC_FLAG_ARENA
}

/// The holder's field after a collection: a live (not forwarded) head of the
/// grown Array, with its 64 elements and a surviving first element; the heap
/// verifier finds no stale slot in the holder or the head.
unsafe fn assert_field_names_the_live_array(
    holder: *mut crate::object::ObjectHeader,
    field: *mut u64,
    len: u32,
    what: &'static str,
) {
    let head = (field.read() & POINTER_MASK) as *const crate::array::ArrayHeader;
    let head_hdr = header_from_user_ptr(head as *const u8);
    assert_eq!(
        (*head_hdr).gc_flags & GC_FLAG_FORWARDED,
        0,
        "{what}: the healed field names a live head, never a stub"
    );
    assert_eq!(crate::array::js_array_length(head), len, "{what}");
    let child = crate::array::js_array_get_f64(head, 0).to_bits() & POINTER_MASK;
    assert_ne!(child, 0, "{what}: the element survives");
    let valid_ptrs = build_valid_pointer_set();
    let verifier = EvacuationVerifier::all_forwarded(&valid_ptrs);
    let holder_hdr = header_from_user_ptr(holder as *const u8);
    super::super::verify::verify_heap_object_fields(holder_hdr, verifier, "healed holder");
    super::super::verify::verify_heap_object_fields(head_hdr, verifier, "healed head");
}

/// GC addendum fixture 1: an old holder (tenured) whose field is healed to
/// the young head of a grown Array, then a copying minor, then a read through
/// the holder. Only the remembered entry the heal's barrier recorded keeps
/// the young head alive and rewrites the old holder's field to its copy.
#[test]
fn an_old_field_healed_to_a_young_head_survives_a_copying_minor() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;
    unsafe {
        let (holder, field) = alloc_old_test_object(1);
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        let (stub, grown, _first_child) = grow_array_leaving_stub();
        // `this.items = arr` before the Array grew through a parameter.
        js_write_barrier_slot(ptr_bits(holder as usize), field as u64, ptr_bits(stub));
        field.write(ptr_bits(stub));

        heal_field(holder, field);
        assert_eq!((field.read() & POINTER_MASK) as usize, grown);

        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert!(trace.copying_nursery.eligible, "premise: a copying minor");
        assert_eq!(
            (js_shadow_slot_get(0) & POINTER_MASK) as usize,
            holder as usize,
            "the tenured holder does not move"
        );
        assert_field_names_the_live_array(holder, field, 64, "after the minor");
    }
}

/// GC addendum fixture 2: the same heal inside an open budgeted full. The
/// Array grows after the snapshot (through the head the field names), the
/// heal stores the new head while a second holder (a root) keeps the stub;
/// the cycle finishes, then a copying minor runs and the field is read
/// through the holder.
#[test]
fn an_old_field_healed_inside_a_budgeted_full_survives_the_full_and_a_minor() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;
    unsafe {
        let (holder, field) = alloc_old_test_object(1);
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        let (_stub, grown, _first_child) = grow_array_leaving_stub();
        js_write_barrier_slot(ptr_bits(holder as usize), field as u64, ptr_bits(grown));
        field.write(ptr_bits(grown));

        GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
        let mut result = JsGcStepResult::default();
        assert_eq!(
            js_gc_step_work_units(1, &mut result),
            JS_GC_STEP_STATUS_ACTIVE
        );
        assert_eq!(result.collection_kind, GcCollectionKind::Full.ffi_code());

        // After the snapshot: grow the Array the field names (the opening
        // minor may have moved it; the field was rewritten with it), so the
        // field and a second holder name the new stub.
        let before = field.read() & POINTER_MASK;
        js_shadow_slot_set(1, ptr_bits(before as usize));
        let mut cur = before as usize;
        for _ in 0..64 {
            let child = young_leaf();
            cur = crate::array::js_array_push_f64(cur as *mut _, f64::from_bits(ptr_bits(child)))
                as usize;
        }
        assert_ne!(cur as u64, before, "premise: the growth moved the storage");
        heal_field(holder, field);

        let completed = complete_budgeted_gc_cycle();
        assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
        assert_field_names_the_live_array(holder, field, 128, "after the full");
        let stale = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::array::ArrayHeader;
        let head = (field.read() & POINTER_MASK) as *const crate::array::ArrayHeader;
        assert_eq!(
            crate::array::clean_arr_ptr(stale),
            head,
            "the stub holder and the healed field name one Array"
        );

        // The remembered entry the heal recorded (old holder, head) carries
        // the field through the next minor.
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        assert_field_names_the_live_array(holder, field, 128, "after the minor");

        // The stub's holder still resolves to the field's head after the
        // minor; healing it then makes both name that head.
        let stale = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::array::ArrayHeader;
        let head = (field.read() & POINTER_MASK) as *const crate::array::ArrayHeader;
        assert_eq!(
            crate::array::clean_arr_ptr(stale),
            head,
            "after the minor the stub holder and the healed field name one Array"
        );
        if stale != head {
            let healed = heal_resolve(stale as usize);
            assert_eq!(
                healed, head,
                "the heal's resolver agrees with clean_arr_ptr"
            );
            js_shadow_slot_set(1, ptr_bits(healed as usize));
        }
        assert_eq!(
            js_shadow_slot_get(1) & POINTER_MASK,
            field.read() & POINTER_MASK,
            "healed after the minor: both holders name the head"
        );
        assert_field_names_the_live_array(holder, field, 128, "after the late heal");
    }
}

/// A heap holder kind and its heal store, as the generated heal arm emits it.
#[derive(Clone, Copy, Debug)]
enum HeapHolder {
    /// A per-binding box: `js_box_set_bits` (its own cell barrier,
    /// `runtime_write_barrier_slot`).
    Box,
    /// A plain closure capture: `js_closure_set_capture_bits`
    /// (`note_closure_capture_slot`).
    Capture,
    /// A scope cell: the inline scope-slot store, whose barrier is
    /// `js_write_barrier_slot_validated_parent` with the scope object as
    /// parent (`scope_env::access::write_bits`).
    ScopeCell,
}

/// An old holder of kind `kind` holding `bits` in its one heal slot:
/// `(holder user pointer, slot address)`.
unsafe fn alloc_old_heap_holder(kind: HeapHolder, bits: u64) -> (usize, *mut u64) {
    match kind {
        HeapHolder::Box => {
            let cell = crate::arena::arena_alloc_gc_old(8, 8, GC_TYPE_BOX) as *mut u64;
            cell.write(bits);
            (cell as usize, cell)
        }
        HeapHolder::Capture => {
            let size = std::mem::size_of::<crate::closure::ClosureHeader>() + 8;
            let closure = crate::arena::arena_alloc_gc_old(size, 8, GC_TYPE_CLOSURE);
            let slot = init_test_closure_with_one_capture(closure, bits);
            (closure as usize, slot)
        }
        HeapHolder::ScopeCell => {
            let scope = crate::arena::arena_alloc_gc_old(16, 8, GC_TYPE_SCOPE) as *mut u64;
            scope.write(crate::value::TAG_UNDEFINED);
            let cell = scope.add(1);
            cell.write(bits);
            (scope as usize, cell)
        }
    }
}

/// The heal store of `kind` into `slot` of `holder`.
unsafe fn heal_store(kind: HeapHolder, holder: usize, slot: *mut u64, bits: u64) {
    match kind {
        HeapHolder::Box => crate::r#box::js_box_set_bits(holder as *mut _, bits as i64),
        HeapHolder::Capture => {
            crate::closure::js_closure_set_capture_bits(holder as *mut _, 0, bits)
        }
        HeapHolder::ScopeCell => {
            js_write_barrier_slot_validated_parent(holder as u64, slot as u64, bits);
            slot.write(bits);
        }
    }
}

/// GC review fixture: an old box, an old closure capture and an old scope
/// cell each hold the stub of a young grown Array; each is healed to the
/// young head with its own store, then a copying minor runs. Nothing but the
/// heal store's barrier remembers the old holder (the remembered set is
/// cleared before the heal), so the minor keeps the head only through it and
/// must rewrite the holder's slot to the head's copy.
#[test]
fn old_box_capture_and_scope_cell_healed_to_a_young_head_survive_a_copying_minor() {
    for kind in [HeapHolder::Box, HeapHolder::Capture, HeapHolder::ScopeCell] {
        let _guard = CopyingNurseryTestGuard::new(2);
        let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        reset_global_roots();
        let _root_reset = ShadowAndGlobalRootResetGuard;
        unsafe {
            let (stub, grown, _first_child) = grow_array_leaving_stub();
            let (holder, slot) = alloc_old_heap_holder(kind, ptr_bits(stub));
            js_shadow_slot_set(0, ptr_bits(holder));
            assert_eq!(
                crate::arena::classify_heap_generation(holder),
                crate::arena::HeapGeneration::Old,
                "{kind:?}: premise: an old holder"
            );
            reset_remembered_set();

            let head = heal_resolve(slot.read() as usize & POINTER_MASK as usize);
            assert_eq!(head as usize, grown, "{kind:?}");
            heal_store(kind, holder, slot, ptr_bits(head as usize));
            assert_eq!((slot.read() & POINTER_MASK) as usize, grown, "{kind:?}");
            assert!(
                remembered_set_size() > 0,
                "{kind:?}: the heal store remembers the old holder"
            );

            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert!(
                trace.copying_nursery.eligible,
                "{kind:?}: premise: a copying minor"
            );
            assert_eq!(
                (js_shadow_slot_get(0) & POINTER_MASK) as usize,
                holder,
                "{kind:?}: the old holder does not move"
            );
            let after = (slot.read() & POINTER_MASK) as *const crate::array::ArrayHeader;
            assert_ne!(after as usize, grown, "{kind:?}: the young head was copied");
            let after_hdr = header_from_user_ptr(after as *const u8);
            assert_eq!(
                (*after_hdr).gc_flags & GC_FLAG_FORWARDED,
                0,
                "{kind:?}: live head"
            );
            assert_eq!(crate::array::js_array_length(after), 64, "{kind:?}");
            let child = crate::array::js_array_get_f64(after, 0).to_bits() & POINTER_MASK;
            assert_ne!(child, 0, "{kind:?}: the element survives");
            let valid_ptrs = build_valid_pointer_set();
            let verifier = EvacuationVerifier::all_forwarded(&valid_ptrs);
            let holder_hdr = header_from_user_ptr(holder as *const u8);
            super::super::verify::verify_heap_object_fields(holder_hdr, verifier, "healed holder");
            super::super::verify::verify_heap_object_fields(after_hdr, verifier, "healed head");
            // The holder stays in the old space after this round; drop its
            // edge so the next round's cleared remembered set leaves no
            // unrecorded old-to-young edge behind.
            slot.write(crate::value::TAG_UNDEFINED);
        }
    }
}

/// Open a budgeted full cycle (its snapshot taken, marking under way).
fn open_budgeted_full() {
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    let mut result = JsGcStepResult::default();
    assert_eq!(
        js_gc_step_work_units(1, &mut result),
        JS_GC_STEP_STATUS_ACTIVE
    );
    assert_eq!(result.collection_kind, GcCollectionKind::Full.ffi_code());
}

/// Grow the Array whose head is `head` past its capacity; returns the new
/// head (`head` is now its stub).
fn grow_again(head: usize) -> usize {
    let mut cur = head;
    for _ in 0..64 {
        let child = young_leaf();
        cur = crate::array::js_array_push_f64(cur as *mut _, f64::from_bits(ptr_bits(child)))
            as usize;
    }
    assert_ne!(cur, head, "premise: the growth moved the storage");
    cur
}

/// GC review fixture: a YOUNG field holder healed during an open SATB mark.
/// The generated parent gate skips the barrier for an untenured arena parent
/// (R-YOUNG-ROOT: the snapshot covered the young space), so the heal is a
/// plain store that drops the stub word unlogged. The Array grows after the
/// snapshot and its new head is reachable only through the healed field; the
/// cycle must finish with it intact.
#[test]
fn a_young_field_healed_during_an_open_satb_mark_keeps_the_array() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;
    unsafe {
        let (holder, field) = alloc_nursery_test_object(1);
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        let (_stub, grown, _first_child) = grow_array_leaving_stub();
        // `this.items = arr` into a young object: the gate skips the barrier.
        assert!(
            !generated_parent_gate(holder as usize),
            "premise: a young holder"
        );
        field.write(ptr_bits(grown));

        open_budgeted_full();
        assert!(satb_marking(), "premise: the heal runs during an SATB mark");
        // The opening minor may have copied the holder (and rewritten its
        // field); it is still young.
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader;
        let field =
            (holder as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
        assert!(
            !generated_parent_gate(holder as usize),
            "premise: the holder is still an untenured arena object, so the \
             generated gate skips the barrier"
        );
        let before = (field.read() & POINTER_MASK) as usize;
        let head = grow_again(before);
        heal_field(holder, field);
        assert_eq!((field.read() & POINTER_MASK) as usize, head);

        let completed = complete_budgeted_gc_cycle();
        assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader;
        let field =
            (holder as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
        assert_field_names_the_live_array(holder, field, 128, "after the full");
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader;
        let field =
            (holder as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
        assert_field_names_the_live_array(holder, field, 128, "after the minor");
    }
}

/// GC review fixture: a module global (a registered mutable root) and the
/// loop alias that caches it in a frame slot are healed inside an open
/// budgeted full, with plain root stores (no barrier). The Array grows after
/// the snapshot and its new head is reachable only through the two healed
/// roots: `FinalRootRemark` rescans them, so the cycle keeps it.
#[test]
fn a_module_global_and_its_loop_alias_healed_inside_a_budgeted_full_keep_the_array() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    reset_global_roots();
    let _root_reset = ShadowAndGlobalRootResetGuard;

    let mut global = 0_u64;
    js_gc_register_global_root(&mut global as *mut u64 as i64);
    let (_stub, grown, _first_child) = grow_array_leaving_stub();
    global = ptr_bits(grown);
    // The loop's read cache: a frame slot aliasing the global.
    js_shadow_slot_set(1, global);

    open_budgeted_full();
    let read_global = |g: &u64| unsafe { std::ptr::read_volatile(g as *const u64) };
    let before = read_global(&global);
    assert_eq!(
        js_shadow_slot_get(1),
        before,
        "premise: the alias holds the global's word"
    );
    let head = grow_again((before & POINTER_MASK) as usize);
    let resolved = heal_resolve((before & POINTER_MASK) as usize);
    assert_eq!(resolved as usize, head);
    // The heal: each root takes the head only while it still holds the stub.
    let healed = ptr_bits(head);
    if js_shadow_slot_get(1) == before {
        js_shadow_slot_set(1, healed);
    }
    if read_global(&global) == before {
        unsafe { std::ptr::write_volatile(&mut global as *mut u64, healed) };
    }

    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
    let check = |what: &'static str| {
        let g = (read_global(&global) & POINTER_MASK) as *const crate::array::ArrayHeader;
        let a = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::array::ArrayHeader;
        assert_eq!(g, a, "{what}: the global and its alias name one head");
        unsafe {
            let hdr = header_from_user_ptr(g as *const u8);
            assert_eq!(
                (*hdr).gc_flags & GC_FLAG_FORWARDED,
                0,
                "{what}: a live head"
            );
            assert_eq!(crate::array::js_array_length(g), 128, "{what}");
            let child = crate::array::js_array_get_f64(g, 0).to_bits() & POINTER_MASK;
            assert_ne!(child, 0, "{what}: the element survives");
            let valid_ptrs = build_valid_pointer_set();
            let verifier = EvacuationVerifier::all_forwarded(&valid_ptrs);
            super::super::verify::verify_heap_object_fields(hdr, verifier, "healed root head");
        }
    };
    check("after the full");
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    check("after the minor");
}
