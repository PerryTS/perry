//! A frame-born closure (FRAMECL) is a precise root of its callee, but no heap
//! object. Its image is the heap birth's with the arena flag clear, so its
//! header alone reads as a malloc cell. Admitted as one, a full marked it and
//! traced it as a malloc parent: its young capture was remembered under a
//! `(page, owner)` entry whose owner is a stack address, and the next minor
//! scanned that owner after the frame was gone (a crash with
//! `PERRY_GC_INCREMENTAL=0`).
//!
//! Each test plants the frame exactly as codegen does: the image in a frame
//! of this thread that is a caller of the collection, its capture word itself
//! a root (the creating frame's root record), and the closure value held by
//! another root (the callee's argument).

use super::super::root_words::frame_root_sabotage;
use super::super::*;
use super::support::*;

fn run_isolated(test: fn()) {
    std::thread::spawn(move || {
        // A runtime thread publishes its stack with its hot TLS; a bare test
        // thread does it here.
        crate::stack_guard::publish_stack_limit();
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        let _barriers = GeneratedWriteBarrierTestGuard::active();
        reset_global_roots();
        reset_remembered_set();
        let _roots = ShadowAndGlobalRootResetGuard;
        test();
        reset_global_roots();
        reset_remembered_set();
    })
    .join()
    .expect("frame-closure root test thread must not panic");
}

const CLOSURE_BYTES: usize = std::mem::size_of::<crate::closure::ClosureHeader>();
/// GcHeader word, closure header, one capture.
const FRAME_WORDS: usize = 1 + CLOSURE_BYTES / 8 + 1;

/// The frame birth's image (`inline_birth::closure_image` with `arena`
/// false): type closure, no flag, the size in the high half.
unsafe fn plant_frame_closure(image: &mut [u64; FRAME_WORDS], capture_bits: u64) -> usize {
    let size = (FRAME_WORDS * 8) as u64;
    image[0] = u64::from(GC_TYPE_CLOSURE) | (size << 32);
    let user = image.as_mut_ptr().add(1) as *mut u8;
    let closure = user as *mut crate::closure::ClosureHeader;
    (*closure).capture_count = 1;
    (*closure).shape_id = crate::closure::shape::function_base_shape(
        crate::closure::shape::FunctionProtoKind::Function,
    );
    (*closure).props = std::ptr::null_mut();
    (*closure).info = test_closure_info();
    image[FRAME_WORDS - 1] = capture_bits;
    user as usize
}

/// How a test drives its full collection.
#[derive(Clone, Copy)]
enum Full {
    Synchronous,
    Stepped,
}

fn run_full(full: Full) {
    match full {
        Full::Synchronous => {
            let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
                kind: GcTriggerKind::OldGenBytes,
                steps_before: Some(GcStepSnapshot::current()),
            });
        }
        Full::Stepped => {
            let mut state =
                GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
            for _ in 0..100_000 {
                if state.phase() == GcCyclePhase::Complete {
                    return;
                }
                state.step(GcWorkBudget::bounded(1));
            }
            panic!("the stepped full did not complete");
        }
    }
}

/// The collector asks from a frame below every mutator frame.
#[inline(never)]
fn asked_from_a_callee(addr: usize) -> bool {
    crate::stack_guard::on_live_native_stack(std::hint::black_box(addr))
}

/// What a full left behind for a frame closure rooted by its callee:
/// `(owner entries naming the frame, frame header marked, capture word)`.
#[inline(never)]
fn full_over_a_rooted_frame_closure(full: Full) -> (usize, bool, u64, usize) {
    let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    assert!(
        crate::arena::pointer_in_nursery(child),
        "premise: a young capture"
    );
    let mut image = [0u64; FRAME_WORDS];
    let user = unsafe { plant_frame_closure(&mut image, ptr_bits(child)) };
    let header = image.as_ptr() as usize;
    assert!(
        asked_from_a_callee(user),
        "premise: the frame is a live frame of this thread"
    );
    // The creating frame's root record lists the capture word.
    js_gc_register_global_root(std::ptr::addr_of_mut!(image[FRAME_WORDS - 1]) as i64);
    // The callee holds the closure value across the collection.
    let argument: &'static mut u64 = Box::leak(Box::new(ptr_bits(user)));
    js_gc_register_global_root(argument as *mut u64 as i64);

    run_full(full);

    let owner_entries = EXTERNAL_DIRTY_SLOT_PAGES.with(|pages| {
        pages
            .borrow()
            .values()
            .flatten()
            .filter(|&&owner| owner == header)
            .count()
    });
    let marked = (image[0] >> 8) as u8 & GC_FLAG_MARKED != 0;
    let capture = std::hint::black_box(&image)[FRAME_WORDS - 1];
    reset_global_roots();
    (owner_entries, marked, capture, child)
}

fn frame_closure_is_not_a_heap_object(full: Full) {
    let (owner_entries, marked, capture, child) = full_over_a_rooted_frame_closure(full);
    assert_eq!(
        owner_entries, 0,
        "no remembered entry may name a frame closure as its owner"
    );
    assert!(!marked, "the collector must not write the frame's header");
    assert_eq!(
        capture & POINTER_MASK,
        child as u64,
        "the capture word is the record's root and still names its child"
    );
}

#[test]
fn a_synchronous_full_leaves_a_frame_closure_root_alone() {
    run_isolated(|| {
        let _release = PreciseRootVerificationOff::new();
        frame_closure_is_not_a_heap_object(Full::Synchronous);
    });
}

#[test]
fn a_stepped_full_leaves_a_frame_closure_root_alone() {
    run_isolated(|| {
        let _release = PreciseRootVerificationOff::new();
        frame_closure_is_not_a_heap_object(Full::Stepped);
    });
}

/// With precise-root verification on, a frame closure root is no producer
/// bug either: admission answers before verification reads its header.
#[test]
fn a_verified_full_accepts_a_frame_closure_root() {
    run_isolated(|| frame_closure_is_not_a_heap_object(Full::Synchronous));
}

/// The sabotage twin: admitting the frame as a heap cell (the old answer)
/// marks its header and remembers its young capture under the stack owner,
/// so the assertions above see the bug.
#[test]
fn admitting_a_frame_closure_root_remembers_a_stack_owner() {
    for full in [Full::Synchronous, Full::Stepped] {
        run_isolated(match full {
            Full::Synchronous => || {
                let _release = PreciseRootVerificationOff::new();
                let _sabotage = frame_root_sabotage::Guard::arm();
                let (owner_entries, marked, _, _) =
                    full_over_a_rooted_frame_closure(Full::Synchronous);
                assert!(owner_entries > 0, "sabotage must remember the stack owner");
                assert!(marked, "sabotage must mark the frame header");
            },
            Full::Stepped => || {
                let _release = PreciseRootVerificationOff::new();
                let _sabotage = frame_root_sabotage::Guard::arm();
                let (owner_entries, marked, _, _) = full_over_a_rooted_frame_closure(Full::Stepped);
                assert!(owner_entries > 0, "sabotage must remember the stack owner");
                assert!(marked, "sabotage must mark the frame header");
            },
        });
    }
}
