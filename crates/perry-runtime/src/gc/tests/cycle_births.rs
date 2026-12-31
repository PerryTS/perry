//! Births while the full marker (`pheap::cmark`) has a cycle open, at every phase
//! of it: asked for, marking, marking complete, sweeping. A cell born in the old
//! space is marked by its birth; nothing else tells the marker of it, because the
//! place that names it was read before the store. A plain object is kept at every phase, and
//! lost while the cycle marks once births do not mark (`PHEAP_SABOTAGE=nobornmark`).
//! A prototype of the realm is kept at every phase too, but by more than its birth
//! mark: it outlives the cycle also under that word, so it has no such control.
use super::super::*;
use super::support::*;
use crate::object::BuiltinConstructorIdentity as Id;
use crate::pheap::{cmark, sweep};
use std::sync::atomic::Ordering::Acquire;

#[derive(Clone, Copy, PartialEq, Debug)]
enum At {
    /// A cycle is asked for; its first young collection has not run.
    Asked,
    /// The marker has read a few words of a long chain.
    Marking,
    /// Marking has terminated; the end has not run.
    Marked,
    /// The end has run and has left the sweep to later steps.
    Sweeping,
}
const PHASES: [At; 4] = [At::Asked, At::Marking, At::Marked, At::Sweeping];

/// The header address of what a birth made.
type Birth = fn() -> usize;

unsafe extern "C-unwind" {
    /// The compiled static read of a core global whose binding slot missed.
    fn js_global_unbuilt_get(pos: u32) -> f64;
}

fn collect_full(kind: GcTriggerKind) {
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind,
        steps_before: Some(GcStepSnapshot::current()),
    });
}

fn keep() -> *mut crate::ObjectHeader {
    (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::ObjectHeader
}

/// Does what `birth` makes at `at` outlive the cycle? On a thread of its own: a
/// sabotaged run leaves the realm naming a freed cell.
fn kept(birth: Birth, realm: bool, at: At, sab: u32) -> bool {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            let _guard = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _scan = ConservativeScanDisabledGuard::new();
            crate::gc::ensure_gc_initialized();
            if realm {
                let _ = crate::object::js_get_global_this();
            }
            // A rooted old object with two fields: a long chain of old objects, which
            // keeps the marker busy, and the place of the birth.
            js_shadow_slot_set(0, ptr_bits(unsafe { alloc_old_test_object(2).0 } as usize));
            let mut next = 0;
            for _ in 0..2000 {
                let cell = unsafe { alloc_old_test_object(1).0 };
                crate::object::js_object_set_field(cell, 0, crate::JSValue::from_bits(next));
                next = ptr_bits(cell as usize);
            }
            crate::object::js_object_set_field(keep(), 0, crate::JSValue::from_bits(next));

            cmark::configure(true, 0, sab);
            cmark::end_by_row_in_tests();
            assert!(cmark::request_start());
            if at != At::Asked {
                let _ = gc_collect_minor();
                assert_eq!(cmark::phase(), cmark::Phase::Marking);
                cmark::births_pay_nothing_in_tests();
                assert!(
                    !cmark::step_words(8),
                    "premise: the chain is not marked yet"
                );
            }
            if matches!(at, At::Marked | At::Sweeping) {
                cmark::run_to_end(0);
                assert_eq!(cmark::phase(), cmark::Phase::Done);
            }
            if at == At::Sweeping {
                collect_full(GcTriggerKind::OldGenBytes);
                assert!(sweep::pending(), "premise: the sweep is not over");
            }

            let header = birth();
            assert_eq!(
                crate::pheap::cell_of(header).map(|cell| cell.generation),
                Some(crate::pheap::Gen::Old),
                "premise: born old"
            );
            if at == At::Asked {
                let _ = gc_collect_minor();
                assert_eq!(cmark::phase(), cmark::Phase::Marking);
            }
            if at != At::Sweeping {
                cmark::run_to_end(0);
                collect_full(GcTriggerKind::Direct);
            }
            pheap_cycle::finish_pending_sweep();
            assert_eq!(cmark::phase(), cmark::Phase::Idle);
            let alive = crate::pheap::is_cell_start(header);
            if alive {
                // The next full, without a marker, keeps it too: its place names it.
                cmark::configure(false, 0, 0);
                collect_full(GcTriggerKind::Direct);
                assert!(crate::pheap::is_cell_start(header), "lost by the next full");
            }
            alive
        })
        .expect("spawn")
        .join()
        .expect("the fixture must not panic")
}

fn check(birth: Birth, realm: bool) {
    for at in PHASES {
        assert!(kept(birth, realm, at, 0), "{at:?}: the birth is lost");
    }
}

/// An old object only a field of an old object names.
fn plain_object() -> usize {
    let born = unsafe { alloc_old_test_object(1).0 } as usize;
    let word = crate::JSValue::from_bits(ptr_bits(born));
    crate::object::js_object_set_field(keep(), 1, word);
    header(born)
}

fn header(user: usize) -> usize {
    assert_ne!(user, 0, "the birth did not bind its object");
    user - GC_HEADER_SIZE
}

#[test]
fn an_old_object_born_in_a_cycle_is_kept_by_its_birth_mark() {
    check(plain_object, false);
    for at in [At::Marking, At::Marked] {
        assert!(
            !kept(plain_object, false, at, cmark::SAB_NOBORNMARK),
            "{at:?}: something else than its birth mark keeps it"
        );
    }
}

/// The first class value of a program births `Function.prototype`.
#[test]
fn a_function_prototype_born_in_a_cycle_is_kept() {
    check(
        || {
            assert_eq!(
                crate::closure::shape::FUNCTION_PROTOTYPE_PTR.load(Acquire),
                0
            );
            let _ = crate::object::class_value::js_class_value(4242);
            header(crate::closure::shape::FUNCTION_PROTOTYPE_PTR.load(Acquire) as usize)
        },
        false,
    );
}

#[test]
fn a_regexp_prototype_born_in_a_cycle_is_kept() {
    check(
        || {
            let regexp = Id::for_name("RegExp").expect("declared");
            assert!(crate::object::birth_without_realm_global(regexp));
            header(crate::array::intrinsic_prototype_addr_if_bound(regexp))
        },
        false,
    );
}

/// `Math` read by compiled code: the read births `Function.prototype` first.
#[test]
fn a_function_prototype_born_by_a_math_read_in_a_cycle_is_kept() {
    check(
        || {
            crate::feature_hooks::js_runtime_install_global_math();
            let at = perry_abi::REALM_GLOBAL_KEYS
                .iter()
                .position(|k| *k == "Math");
            let _ = unsafe { js_global_unbuilt_get(at.expect("declared") as u32) };
            header(crate::closure::shape::FUNCTION_PROTOTYPE_PTR.load(Acquire) as usize)
        },
        false,
    );
}

fn lazy(identity: Id) -> usize {
    assert_eq!(
        crate::array::intrinsic_prototype_addr_if_bound(identity),
        0,
        "premise: not born yet"
    );
    header(crate::array::intrinsic_prototype_addr(identity))
}

#[test]
fn a_lazy_prototype_born_in_a_cycle_is_kept() {
    check(|| lazy(Id::Map), true);
}

#[test]
fn a_typed_array_prototype_born_in_a_cycle_is_kept() {
    check(|| lazy(Id::Int32Array), true);
}
