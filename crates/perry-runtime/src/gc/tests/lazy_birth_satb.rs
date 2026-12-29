//! A lazy family born while an incremental full marks (CHAINIMG, R-DECL-FILL)
//! keeps its prototype and every value filled into it through the sweep.
//!
//! `birth_lazy_family` allocates the prototype old, on its declared layout
//! (`layout_desc::alloc_layout_prototype`), fills each declared slot with a
//! fresh function, accessor pair or string, and publishes the prototype on
//! the constructor (`prototype`) and in the realm's intrinsic row. When the
//! mark has already traced the constructor and the realm, nothing it traces
//! later names the newborn. The snapshot rule covers it by allocate-black:
//! the cycle sets the birth colour from its first slice
//! (`GcCycleState::new_full` -> `set_birth_extra_flags(GC_FLAG_MARKED)`), the
//! old allocator stamps it (`arena_alloc_gc_old_registered`) and
//! `gc_note_cycle_birth` moves it to the block's mark bits; the fill values
//! are young births with the same colour.
//!
//! Two births are checked: one after the mark traced the holder (the
//! constructor, or the roots for EventTarget), and one in the mutator window
//! after the final root remark (`AtomicFinalizeSubphase::WeakProcessing`),
//! where no root observation follows and the birth colour alone keeps the
//! newborn. Map is born by an ask (`realm_intrinsic_addr`, the indirect
//! path); EventTarget is born inside realm setup's core phase (perf_hooks'
//! `Performance extends EventTarget`), its only birth, so the realm itself is
//! set up mid-cycle. The sabotage twin births in the post-remark window with
//! the colour cleared and the SATB log dropped: the sweep frees the published
//! prototype. (A birth before the remark is also kept by the remark itself,
//! which re-scans the realm's rows: the post-remark window is where the
//! colour alone decides.)

use super::super::barrier::satb::SATB_LOG_SABOTAGED;
use super::super::*;
use super::support::*;
use crate::object::BuiltinConstructorIdentity as Id;
use crate::object::runtime_layouts as rl;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

/// The family's declared layout: its descriptor and its layout word.
fn layout_of(identity: Id) -> (*const crate::object::layout_desc::PerryLayoutDesc, u32) {
    match identity {
        Id::Map => (rl::MAP_PROTOTYPE::desc(), rl::MAP_PROTOTYPE::WORD),
        Id::EventTarget => (
            rl::EVENT_TARGET_PROTOTYPE::desc(),
            rl::EVENT_TARGET_PROTOTYPE::WORD,
        ),
        Id::Int32Array => (
            rl::INT32_ARRAY_PROTOTYPE::desc(),
            rl::INT32_ARRAY_PROTOTYPE::WORD,
        ),
        _ => unreachable!(),
    }
}

/// Every declared slot of `proto` (born on `desc`), in key order.
unsafe fn filled_slots(
    proto: usize,
    desc: *const crate::object::layout_desc::PerryLayoutDesc,
) -> Vec<u64> {
    let d = &*desc;
    let obj = proto as *mut crate::object::ObjectHeader;
    let slots = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj));
    (0..d.key_count as usize)
        .map(|pos| *slots.add((*d.keys.add(pos)).slot as usize))
        .collect()
}

fn pointer_of(bits: u64) -> Option<usize> {
    super::super::layout::layout_pointer_bearing_bits(bits)
        .then_some((bits & POINTER_MASK) as usize)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// During mark propagation, after the holder was traced.
    AfterHolderTraced,
    /// In the post-remark mutator window: no root observation follows.
    AfterRemark,
}

/// Birth `identity` while a sliced full is open at `when`, finish the full,
/// and report whether the prototype survived (every filled slot is read
/// after a following minor). `sabotaged`: the birth runs with the birth colour
/// cleared and the SATB log dropped.
fn lazy_birth_during_full(identity: Id, when: When, sabotaged: bool) -> bool {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || unsafe {
            let _copying = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _scan = ConservativeScanDisabledGuard::new();
            reset_global_roots();
            let _roots = ShadowAndGlobalRootResetGuard;
            crate::gc::ensure_gc_initialized();
            let event_target = identity == Id::EventTarget;
            // Map: the realm exists and binds the constructor; the family is
            // born by the first ask. EventTarget: born by realm setup, which
            // runs inside the cycle below.
            if !event_target {
                let _ = crate::object::js_get_global_this();
                let holder = crate::array::intrinsic_constructor_addr_if_bound(identity);
                assert_ne!(holder, 0, "premise: the realm bound the constructor");
                assert_eq!(
                    crate::array::intrinsic_prototype_addr_if_bound(identity),
                    0,
                    "premise: the family is not born yet"
                );
            }
            // Weak holders give the post-remark weak processing work to
            // park on (`When::AfterRemark`).
            // (WeakRef reads its prototype from the realm, so only the Map
            // case seeds them: EventTarget's realm is set up mid-cycle.)
            crate::weakref::test_support::clear_weak_holders();
            let mut weak_roots = Vec::new();
            assert!(!(event_target && when == When::AfterRemark), "EventTarget is born only by realm setup");
            for _ in 0..if when == When::AfterRemark { 8 } else { 0 } {
                let (target, _) = alloc_old_test_object(0);
                let weak = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(target as usize)));
                let root = Box::into_raw(Box::new(ptr_bits(weak as usize)));
                js_gc_register_global_root(root as i64);
                weak_roots.push(root);
            }
            if event_target {
                assert_eq!(
                    crate::array::intrinsic_constructor_addr_if_bound(identity),
                    0,
                    "premise: no realm yet, so EventTarget is unborn until the setup below"
                );
            }
            // A rooted old marker: traced at the root scan.
            let (marker, _) = alloc_old_test_object(0);
            let marker_root = Box::into_raw(Box::new(ptr_bits(marker as usize)));
            js_gc_register_global_root(marker_root as i64);
            // The realm, the constructor and the marker are old: the full
            // judges them, and traces them before the birth below.
            promote_young_space_for_tests();
            let marker = (*marker_root & POINTER_MASK) as usize;
            let holder = if event_target {
                marker
            } else {
                let holder = crate::array::intrinsic_constructor_addr_if_bound(identity);
                assert!(!crate::arena::pointer_in_nursery(holder), "premise: the constructor is old");
                holder
            };

            // A long old chain keeps the cycle marking while the birth lands.
            let mut next = NUMBER;
            let mut tail = 0usize;
            for i in 0..256 {
                let (c, c_fields) = alloc_old_test_object(1);
                c_fields.write(next);
                next = ptr_bits(c as usize);
                if i == 0 {
                    tail = c as usize;
                }
            }
            let chain_root = Box::into_raw(Box::new(next));
            js_gc_register_global_root(chain_root as i64);

            let mut state = GcCycleState::new_full(trace_snapshot());
            state.set_progress_kind(GcProgressKind::NormalIncremental);
            match when {
                When::AfterHolderTraced => {
                    for _ in 0..100_000 {
                        if satb_marking() && is_marked(holder) {
                            break;
                        }
                        state.step(GcWorkBudget::bounded(1));
                    }
                    assert!(
                        satb_marking() && is_marked(holder) && !is_marked(tail),
                        "premise: the holder is traced while the cycle still marks"
                    );
                }
                When::AfterRemark => {
                    // Parked inside weak processing with holders pending: the
                    // mutator window after the final root remark (the weak
                    // read barrier tests' park).
                    let mut steps = 0usize;
                    while state.atomic_finalize_subphase_for_tests() != Some("weak_processing")
                        || crate::weakref::test_support::full_weak_processing_work_units() < 1
                    {
                        state.step(GcWorkBudget::bounded(1));
                        steps += 1;
                        assert!(steps < 200_000, "premise: weak processing was never reached");
                    }
                    assert!(is_marked(tail), "premise: the mark is complete");
                }
            }
            assert_ne!(
                gc_birth_extra_flags() & GC_FLAG_MARKED,
                0,
                "premise: the cycle births black"
            );

            // THE SUBJECT: the family's birth inside the open full.
            if sabotaged {
                super::super::barrier::set_birth_extra_flags(0);
                SATB_LOG_SABOTAGED.with(|s| s.set(true));
            }
            // %TypedArray%.prototype before the ask: born by realm setup
            // (an old object the snapshot reaches) or by this ask (born black).
            let ta_before = crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR
                .load(std::sync::atomic::Ordering::Acquire) as usize;
            let proto = if event_target {
                let _ = crate::object::js_get_global_this();
                crate::array::intrinsic_prototype_addr_if_bound(identity)
            } else {
                crate::array::intrinsic_prototype_addr(identity)
            };
            if sabotaged {
                SATB_LOG_SABOTAGED.with(|s| s.set(false));
                super::super::barrier::set_birth_extra_flags(GC_FLAG_MARKED);
            }
            assert_ne!(proto, 0, "the family was not born");
            assert!(!crate::arena::pointer_in_nursery(proto), "premise: the prototype is born old");
            let (desc, word) = layout_of(identity);
            assert_eq!(
                (*(proto as *mut crate::object::ObjectHeader)).parent_class_id,
                word,
                "premise: born on its declared layout"
            );
            let values = filled_slots(proto, desc);
            assert!(
                values.iter().all(|&b| b != crate::value::TAG_HOLE),
                "every declared slot is filled at birth"
            );
            // DECLBIRTH1: a kind prototype is born linked to
            // `%TypedArray%.prototype`, itself born on its declared layout
            // (by this ask, or before it by the realm): both are checked.
            let ta_proto = if identity == Id::Int32Array {
                let ta = crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Acquire) as usize;
                assert_ne!(ta, 0, "premise: %TypedArray%.prototype is born");
                assert_eq!(
                    (*(ta as *mut crate::object::ObjectHeader)).parent_class_id,
                    rl::TYPED_ARRAY_PROTOTYPE::WORD,
                    "premise: %TypedArray%.prototype born on its declared layout"
                );
                let ta_values = filled_slots(ta, rl::TYPED_ARRAY_PROTOTYPE::desc());
                assert!(ta_values.iter().all(|&b| b != crate::value::TAG_HOLE), "every %TypedArray%.prototype slot is filled");
                // Born by this ask: born black with its fills. Born before the
                // cycle: reached through the snapshot, marked once the mark is
                // complete (AfterRemark); its survival is checked after the
                // cycle either way.
                if !sabotaged && (ta_before == 0 || when == When::AfterRemark) {
                    assert!(ta_before == 0 || ta_before == ta, "%TypedArray%.prototype was replaced");
                    assert!(is_marked(ta), "%TypedArray%.prototype is marked");
                    for (pos, &b) in ta_values.iter().enumerate() {
                        if let Some(p) = pointer_of(b) {
                            assert!(is_marked(p), "a %TypedArray%.prototype fill value is marked (pos {pos})");
                        }
                    }
                }
                Some(ta)
            } else {
                None
            };
            if !sabotaged {
                assert!(is_marked(proto), "the prototype is born marked");
                for (pos, &b) in values.iter().enumerate() {
                    if let Some(p) = pointer_of(b) {
                        assert!(
                            is_marked(p),
                            "a fill value is born marked (pos {pos} {b:#x} type {} young {} img {})",
                            (*header_from_user_ptr(p as *const u8)).obj_type,
                            crate::arena::pointer_in_nursery(p),
                            !heap_objects().contains(&p)
                        );
                    }
                }
            }

            let _ = state.run_to_completion();

            let kept = heap_objects().contains(&proto);
            if !kept {
                // The realm names a freed prototype: leave the thread without
                // touching it again.
                drop(Box::from_raw(chain_root));
                drop(Box::from_raw(marker_root));
                return false;
            }
            // The young fill values are the next minor's: it traces them from
            // the old prototype (the fills were barriered stores).
            let _ = gc_collect_minor();
            assert_eq!(
                crate::array::intrinsic_prototype_addr(identity),
                proto,
                "the never-moving prototype moved"
            );
            let after = filled_slots(proto, desc);
            assert_eq!(after.len(), values.len());
            for &b in &after {
                assert_ne!(b, crate::value::TAG_HOLE, "a filled slot reads a hole");
                if let Some(p) = pointer_of(b) {
                    assert!(heap_objects().contains(&p), "a filled value was freed ({b:#x})");
                }
            }
            if let Some(ta) = ta_proto {
                assert!(heap_objects().contains(&ta), "%TypedArray%.prototype was freed");
                for b in filled_slots(ta, rl::TYPED_ARRAY_PROTOTYPE::desc()) {
                    assert_ne!(b, crate::value::TAG_HOLE, "a %TypedArray%.prototype slot reads a hole");
                    if let Some(p) = pointer_of(b) {
                        assert!(heap_objects().contains(&p), "a %TypedArray%.prototype fill value was freed ({b:#x})");
                    }
                }
            }
            let stats = verify_old_to_young_edges_covered();
            assert_eq!(stats.missing_edges, 0, "an old-to-young fill edge is unremembered");
            drop(Box::from_raw(chain_root));
            drop(Box::from_raw(marker_root));
            true
        })
        .expect("spawn lazy-birth fixture thread")
        .join()
        .expect("lazy-birth fixture thread must not panic")
}

#[test]
fn a_map_born_by_an_ask_after_its_constructor_was_traced_keeps_its_prototype_and_fills() {
    assert!(lazy_birth_during_full(
        Id::Map,
        When::AfterHolderTraced,
        false
    ));
}

#[test]
fn a_map_born_by_an_ask_after_the_final_remark_keeps_its_prototype_and_fills() {
    assert!(lazy_birth_during_full(Id::Map, When::AfterRemark, false));
}

#[test]
fn an_int32_array_born_by_an_ask_after_its_constructor_was_traced_keeps_its_prototypes_and_fills() {
    assert!(lazy_birth_during_full(
        Id::Int32Array,
        When::AfterHolderTraced,
        false
    ));
}

#[test]
fn an_int32_array_born_by_an_ask_after_the_final_remark_keeps_its_prototypes_and_fills() {
    assert!(lazy_birth_during_full(
        Id::Int32Array,
        When::AfterRemark,
        false
    ));
}

#[test]
fn an_event_target_born_by_realm_setup_after_the_roots_were_traced_keeps_its_prototype_and_fills() {
    assert!(lazy_birth_during_full(
        Id::EventTarget,
        When::AfterHolderTraced,
        false
    ));
}

#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
fn with_the_birth_colour_and_log_sabotaged_a_post_remark_lazy_birth_is_lost() {
    assert!(
        !lazy_birth_during_full(Id::Map, When::AfterRemark, true),
        "with no black birth and no log nothing keeps a prototype born after the last root observation"
    );
}

#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
fn with_the_birth_colour_and_log_sabotaged_a_post_remark_int32_array_birth_is_lost() {
    assert!(
        !lazy_birth_during_full(Id::Int32Array, When::AfterRemark, true),
        "with no black birth and no log nothing keeps a kind prototype born after the last root observation"
    );
}
