//! The Function family born by the first class value while an incremental full
//! marks (CLASSREALM, `ensure_function_intrinsics`) keeps its prototype and
//! the class's link to it through the sweep.
//!
//! The first class value mint (`js_class_value`) reads `%Function.prototype%`
//! for the class constructor's [[Prototype]]; with no realm global yet that
//! births the Function family alone: an old prototype (and `%Object.prototype%`
//! before it) plus a young constructor. When the mark has already traced the
//! roots, or when the birth lands after the final root remark, only
//! allocate-black keeps the newborn (`GcCycleState::new_full` sets the birth
//! colour, `gc_note_cycle_birth` seeds the mark). Case A births after the mark
//! traced a rooted holder, case B in the post-remark window. The twin clears
//! the colour and drops the SATB log around the birth in case B and shows the
//! prototype lost (same structure as `lazy_birth_satb.rs`).
//!
//! The other births without a realm global take the same post-remark case
//! and twin: a lone regex-family birth (REGEXREALM,
//! `birth_without_realm_global(%RegExp%)`: the family's own builders, its
//! prototype born old) and a namespace birth (GLOBALLAZY1, `Math` through
//! `js_global_unbuilt_get`: the namespace builder under its own
//! `RealmBirthScope`, the object noted in the realm's namespace cell). The
//! namespace and its methods are born young (a root of the realm's namespace
//! cell carries them through the minor); the old objects that read births and
//! only the birth colour keeps are the Function family it births first, the
//! [[Prototype]] of every Math method.

use super::super::barrier::satb::SATB_LOG_SABOTAGED;
use super::super::*;
use super::support::*;

const CLASS_ID: i32 = 4242;

unsafe extern "C-unwind" {
    /// The compiled static read of a core data global whose binding slot
    /// missed (`error/global_ref.rs`), called through its ABI symbol as
    /// compiled code calls it.
    fn js_global_unbuilt_get(pos: u32) -> f64;
}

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

#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// During mark propagation, after the rooted holder was traced.
    AfterHolderTraced,
    /// In the post-remark mutator window: no root observation follows.
    AfterRemark,
}

/// The birth a fixture runs while the full is open.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Subject {
    /// The first class value mint births the Function family.
    ClassValue,
    /// A lone regex-family birth: `%RegExp%` with no realm global.
    RegexFamily,
    /// A compiled read of `Math` before the realm global exists.
    MathNamespace,
}

fn regexp_identity() -> crate::object::BuiltinConstructorIdentity {
    crate::object::BuiltinConstructorIdentity::for_name("RegExp").expect("RegExp is declared")
}

/// Is the subject's family or namespace still unborn (and the realm global)?
fn subject_unborn(subject: Subject) -> bool {
    let no_global = !crate::object::global_this_is_materialized();
    no_global
        && match subject {
            Subject::ClassValue => {
                crate::closure::shape::FUNCTION_PROTOTYPE_PTR
                    .load(std::sync::atomic::Ordering::Acquire)
                    == 0
            }
            Subject::RegexFamily => {
                crate::array::intrinsic_pair_addr_if_bound(regexp_identity()) == (0, 0)
            }
            Subject::MathNamespace => {
                crate::closure::shape::FUNCTION_PROTOTYPE_PTR
                    .load(std::sync::atomic::Ordering::Acquire)
                    == 0
                    && !crate::value::JSValue::from_bits(
                        crate::array::realm_namespace_value("Math").to_bits(),
                    )
                    .is_pointer()
            }
        }
}

/// Mint the first class value while a sliced full is open at `when`, finish
/// the full, then a minor; report whether `Function.prototype` survived with
/// its identity, the class constructor linked to it and a working call.
/// `sabotaged`: the birth runs with the birth colour cleared and the SATB log
/// dropped.
fn function_birth_during_full(when: When, sabotaged: bool) -> bool {
    birth_during_full(Subject::ClassValue, when, sabotaged)
}

/// Run `subject`'s birth while a sliced full is open at `when`, finish the
/// full, then a minor; report whether the born object (Function.prototype,
/// RegExp.prototype, the Math namespace) survived with its identity, its
/// realm cell and a working call. `sabotaged` as above.
fn birth_during_full(subject: Subject, when: When, sabotaged: bool) -> bool {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || unsafe {
            let _copying = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _scan = ConservativeScanDisabledGuard::new();
            reset_global_roots();
            let _roots = ShadowAndGlobalRootResetGuard;
            crate::gc::ensure_gc_initialized();
            // No realm global: the subject is the family's first birth.
            assert_eq!(
                crate::closure::shape::FUNCTION_PROTOTYPE_PTR
                    .load(std::sync::atomic::Ordering::Acquire),
                0,
                "premise: Function is not born yet"
            );
            assert!(
                subject_unborn(subject),
                "premise: the subject is not born yet"
            );
            if subject == Subject::MathNamespace {
                // What a program that reads `Math` installs at start-up: the
                // namespace factory (no globalThis touch).
                crate::feature_hooks::js_runtime_install_global_math();
            }
            crate::weakref::test_support::clear_weak_holders();
            let mut weak_roots = Vec::new();
            for _ in 0..if when == When::AfterRemark { 8 } else { 0 } {
                let (target, _) = alloc_old_test_object(0);
                // Not `js_weakref_new`: its `%WeakRef.prototype%` read is globalThis'
                // first touch, which would birth Function before the cycle opens.
                let weak = crate::weakref::test_support::weakref_without_realm(f64::from_bits(
                    ptr_bits(target as usize),
                ));
                let root = Box::into_raw(Box::new(ptr_bits(weak as usize)));
                js_gc_register_global_root(root as i64);
                weak_roots.push(root);
            }
            // A rooted old marker: traced at the root scan.
            let (marker, _) = alloc_old_test_object(0);
            let marker_root = Box::into_raw(Box::new(ptr_bits(marker as usize)));
            js_gc_register_global_root(marker_root as i64);
            promote_young_space_for_tests();
            let holder = (*marker_root & POINTER_MASK) as usize;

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
                        "premise: the roots are traced while the cycle still marks"
                    );
                }
                When::AfterRemark => {
                    let mut steps = 0usize;
                    while state.atomic_finalize_subphase_for_tests() != Some("weak_processing")
                        || crate::weakref::test_support::full_weak_processing_work_units() < 1
                    {
                        state.step(GcWorkBudget::bounded(1));
                        steps += 1;
                        assert!(
                            steps < 200_000,
                            "premise: weak processing was never reached"
                        );
                    }
                    assert!(is_marked(tail), "premise: the mark is complete");
                }
            }
            assert_ne!(
                gc_birth_extra_flags() & GC_FLAG_MARKED,
                0,
                "premise: the cycle births black"
            );

            assert!(
                subject_unborn(subject),
                "premise: nothing before the birth births the subject"
            );
            // THE SUBJECT: the birth without a realm global.
            if sabotaged {
                super::super::barrier::set_birth_extra_flags(0);
                SATB_LOG_SABOTAGED.with(|s| s.set(true));
            }
            let mut class = 0f64;
            match subject {
                Subject::ClassValue => {
                    class = crate::object::class_value::js_class_value(CLASS_ID);
                }
                Subject::RegexFamily => {
                    assert!(
                        crate::object::birth_without_realm_global(regexp_identity()),
                        "RegExp has its own birth point"
                    );
                }
                Subject::MathNamespace => {
                    let pos = perry_abi::REALM_GLOBAL_KEYS
                        .iter()
                        .position(|k| *k == "Math")
                        .expect("Math is a declared core global");
                    class = js_global_unbuilt_get(pos as u32);
                }
            }
            if sabotaged {
                SATB_LOG_SABOTAGED.with(|s| s.set(false));
                super::super::barrier::set_birth_extra_flags(GC_FLAG_MARKED);
            }
            let born_addr = || -> usize {
                match subject {
                    Subject::ClassValue | Subject::MathNamespace => {
                        crate::closure::shape::FUNCTION_PROTOTYPE_PTR
                            .load(std::sync::atomic::Ordering::Acquire)
                            as usize
                    }
                    Subject::RegexFamily => {
                        crate::array::intrinsic_prototype_addr_if_bound(regexp_identity())
                    }
                }
            };
            let math_ns = || -> usize {
                let v = crate::array::realm_namespace_value("Math").to_bits();
                if crate::value::JSValue::from_bits(v).is_pointer() {
                    (v & POINTER_MASK) as usize
                } else {
                    0
                }
            };
            let proto = born_addr();
            assert_ne!(proto, 0, "the birth did not bind its object");
            assert!(
                !crate::arena::pointer_in_nursery(proto),
                "premise: the object is born old"
            );
            assert!(
                !crate::object::global_this_is_materialized(),
                "premise: the birth built no realm global"
            );
            if subject == Subject::MathNamespace {
                assert_ne!(
                    math_ns(),
                    0,
                    "the read noted the namespace in its realm cell"
                );
                assert_eq!(
                    class.to_bits() & POINTER_MASK,
                    math_ns() as u64,
                    "the compiled read answers the namespace in the realm cell"
                );
            }
            if !sabotaged {
                assert!(is_marked(proto), "the born object is born marked");
            }

            let _ = state.run_to_completion();

            if !heap_objects().contains(&proto) {
                // The realm names a freed object: leave without touching it.
                drop(Box::from_raw(chain_root));
                drop(Box::from_raw(marker_root));
                return false;
            }
            let _ = gc_collect_minor();
            assert_eq!(born_addr(), proto, "the never-moving object moved");
            let key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1u32);
            let k = f64::from_bits(crate::value::STRING_TAG | key as u64);
            match subject {
                Subject::ClassValue => {
                    // The class constructor is pinned old and never moves.
                    let class_after = crate::object::class_value::js_class_value(CLASS_ID);
                    assert_eq!(
                        class_after.to_bits(),
                        class.to_bits(),
                        "the class value changed"
                    );
                    let want = crate::value::POINTER_TAG | proto as u64;
                    assert_eq!(
                        crate::object::js_object_get_prototype_of(class_after).to_bits(),
                        want,
                        "the class constructor's [[Prototype]] is Function.prototype"
                    );
                    assert_eq!(
                        crate::array::function_prototype_addr(),
                        proto,
                        "the identity reader answers the born prototype"
                    );
                    let r = crate::object::builtin_proto::complete_call(
                        class_after,
                        b"hasOwnProperty",
                        &[k],
                    )
                    .to_bits();
                    assert_eq!(
                        r,
                        crate::value::TAG_FALSE,
                        "a method call through the chain"
                    );
                }
                Subject::RegexFamily => {
                    let ctor = crate::array::intrinsic_constructor_addr_if_bound(regexp_identity());
                    assert_ne!(ctor, 0, "the RegExp constructor stays bound");
                    let proto_v = crate::value::js_nanbox_pointer(proto as i64);
                    let exec = crate::string::js_string_from_bytes(b"exec".as_ptr(), 4u32);
                    let exec = f64::from_bits(crate::value::STRING_TAG | exec as u64);
                    let r = crate::object::builtin_proto::complete_call(
                        proto_v,
                        b"hasOwnProperty",
                        &[exec],
                    )
                    .to_bits();
                    assert_eq!(
                        r,
                        crate::value::TAG_TRUE,
                        "RegExp.prototype keeps its members"
                    );
                    let r = crate::object::builtin_proto::complete_call(
                        proto_v,
                        b"hasOwnProperty",
                        &[k],
                    )
                    .to_bits();
                    assert_eq!(
                        r,
                        crate::value::TAG_FALSE,
                        "a method call through the chain"
                    );
                }
                Subject::MathNamespace => {
                    // The young namespace, carried through the minor by its cell.
                    let ns = crate::value::js_nanbox_pointer(math_ns() as i64);
                    let abs = crate::string::js_string_from_bytes(b"abs".as_ptr(), 3u32);
                    let abs = crate::object::js_object_get_field_by_name(
                        (ns.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader,
                        abs,
                    );
                    let want = crate::value::POINTER_TAG | proto as u64;
                    assert_eq!(
                        crate::object::js_object_get_prototype_of(f64::from_bits(abs.bits()))
                            .to_bits(),
                        want,
                        "Math.abs's [[Prototype]] is the born Function.prototype"
                    );
                    let r = crate::object::builtin_proto::complete_call(ns, b"abs", &[-3.0]);
                    assert_eq!(r, 3.0, "Math.abs through the born namespace");
                    let r =
                        crate::object::builtin_proto::complete_call(ns, b"hasOwnProperty", &[k])
                            .to_bits();
                    assert_eq!(
                        r,
                        crate::value::TAG_FALSE,
                        "a method call through the chain"
                    );
                }
            }
            let stats = verify_old_to_young_edges_covered();
            assert_eq!(
                stats.missing_edges, 0,
                "an old-to-young edge is unremembered"
            );
            drop(Box::from_raw(chain_root));
            drop(Box::from_raw(marker_root));
            true
        })
        .expect("spawn function-birth fixture thread")
        .join()
        .expect("function-birth fixture thread must not panic")
}

#[test]
fn a_function_family_born_by_the_first_class_value_after_the_roots_were_traced_survives() {
    assert!(function_birth_during_full(When::AfterHolderTraced, false));
}

#[test]
fn a_function_family_born_by_the_first_class_value_after_the_final_remark_survives() {
    assert!(function_birth_during_full(When::AfterRemark, false));
}

#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
fn with_the_birth_colour_and_log_sabotaged_a_post_remark_function_birth_is_lost() {
    assert!(
        !function_birth_during_full(When::AfterRemark, true),
        "with no black birth and no log nothing keeps a Function.prototype born after the last root observation"
    );
}

#[test]
fn a_regex_family_born_alone_after_the_final_remark_survives() {
    assert!(birth_during_full(
        Subject::RegexFamily,
        When::AfterRemark,
        false
    ));
}

#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
fn with_the_birth_colour_and_log_sabotaged_a_post_remark_regex_family_birth_is_lost() {
    assert!(
        !birth_during_full(Subject::RegexFamily, When::AfterRemark, true),
        "with no black birth and no log nothing keeps a RegExp.prototype born after the last root observation"
    );
}

#[test]
fn a_math_namespace_born_by_an_unbuilt_global_read_after_the_final_remark_survives() {
    assert!(birth_during_full(
        Subject::MathNamespace,
        When::AfterRemark,
        false
    ));
}

#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
fn with_the_birth_colour_and_log_sabotaged_a_post_remark_math_namespace_birth_is_lost() {
    assert!(
        !birth_during_full(Subject::MathNamespace, When::AfterRemark, true),
        "with no black birth and no log nothing keeps the Function.prototype a post-remark Math read births"
    );
}

fn budgeted_step() {
    let mut out = JsGcStepResult::default();
    js_gc_step_work_units(1, &mut out);
}

fn minors_in_cycle() -> u64 {
    super::super::minor_in_cycle::MINORS_IN_CYCLE.with(std::cell::Cell::get)
}

/// The Math namespace a compiled read births while the pacer's budgeted full
/// marks, then promoted by minors that run inside that open full
/// (R-MINOR-IN-CYCLE): the namespace and `Math.max` turn old untraced by the
/// full, named only by the realm namespace cell (a root the full already
/// scanned) and by the namespace. After the full they are intact and
/// `Math.max(1, 2)` answers 2.
#[test]
#[ignore = "opens a budgeted full, which the page heap has not; successor on the full marker branch: pheap sabotage_nobornmark_is_caught_by_an_old_birth and _by_a_promotion"]
fn a_math_namespace_promoted_by_minors_inside_the_open_full_stays_intact() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| unsafe {
            let _copying = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _scan = ConservativeScanDisabledGuard::new();
            reset_global_roots();
            let _roots = ShadowAndGlobalRootResetGuard;
            crate::gc::ensure_gc_initialized();
            crate::feature_hooks::js_runtime_install_global_math();
            assert!(
                subject_unborn(Subject::MathNamespace),
                "premise: Math is not born yet"
            );

            // A rooted old marker, then a long old chain that keeps the full marking.
            let (marker, _) = alloc_old_test_object(0);
            let marker_root = Box::into_raw(Box::new(ptr_bits(marker as usize)));
            js_gc_register_global_root(marker_root as i64);
            let mut next = NUMBER;
            let mut tail = 0usize;
            for i in 0..2000 {
                let (c, c_fields) = alloc_old_test_object(1);
                c_fields.write(next);
                next = ptr_bits(c as usize);
                if i == 0 {
                    tail = c as usize;
                }
            }
            let chain_root = Box::into_raw(Box::new(next));
            js_gc_register_global_root(chain_root as i64);

            // Open the pacer's budgeted full as a park does, past the roots.
            assert!(!gc_budgeted_cycle_active());
            policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
            assert_eq!(policy::gc_park_try_start_old_reclaim(), Some("pending"));
            for _ in 0..100_000 {
                if satb_marking() && is_marked(marker as usize) {
                    break;
                }
                budgeted_step();
            }
            assert!(
                satb_marking() && is_marked(marker as usize) && !is_marked(tail),
                "premise: the roots are traced while the full still marks"
            );

            assert!(
                subject_unborn(Subject::MathNamespace),
                "premise: nothing before the read births Math"
            );
            let pos = perry_abi::REALM_GLOBAL_KEYS
                .iter()
                .position(|k| *k == "Math")
                .expect("Math is a declared core global");
            let read = js_global_unbuilt_get(pos as u32);
            assert!(
                crate::value::JSValue::from_bits(read.to_bits()).is_pointer(),
                "the read answers Math"
            );
            assert!(
                !crate::object::global_this_is_materialized(),
                "premise: no realm global"
            );

            let ns = || -> usize {
                let v = crate::array::realm_namespace_value("Math").to_bits();
                assert!(
                    crate::value::JSValue::from_bits(v).is_pointer(),
                    "the realm cell names Math"
                );
                (v & POINTER_MASK) as usize
            };
            let max = |ns: usize| -> usize {
                let key = crate::string::js_string_from_bytes(b"max".as_ptr(), 3u32);
                let v = crate::object::js_object_get_field_by_name(
                    ns as *const crate::object::ObjectHeader,
                    key,
                );
                assert!(
                    crate::value::JSValue::from_bits(v.bits()).is_pointer(),
                    "Math.max is a function"
                );
                (v.bits() & POINTER_MASK) as usize
            };
            let old = |addr: usize| {
                crate::arena::classify_heap_generation(addr) == crate::arena::HeapGeneration::Old
            };
            assert!(
                crate::arena::pointer_in_nursery(ns()),
                "premise: Math is born young"
            );
            assert!(
                crate::arena::pointer_in_nursery(max(ns())),
                "premise: Math.max is born young"
            );

            // Minors inside the open full until both are promoted.
            let before = minors_in_cycle();
            {
                let _age = crate::gc::tenuring::set_survivals_for_test(1);
                for _ in 0..8 {
                    if old(ns()) && old(max(ns())) {
                        break;
                    }
                    let _ = gc_collect_minor();
                }
            }
            let ns_old = ns();
            let max_old = max(ns_old);
            assert!(
                old(ns_old) && old(max_old),
                "premise: Math and Math.max are promoted"
            );
            assert!(
                minors_in_cycle() > before,
                "premise: the minors ran inside the full"
            );
            assert!(
                gc_budgeted_cycle_active(),
                "premise: the full is still open"
            );
            assert!(satb_marking(), "premise: the full still marks");

            for _ in 0..1_000_000 {
                if !gc_budgeted_cycle_active() {
                    break;
                }
                budgeted_step();
            }
            assert!(!gc_budgeted_cycle_active(), "the full completes");

            let live = heap_objects();
            assert!(
                live.contains(&ns_old),
                "the promoted Math namespace is kept"
            );
            assert!(live.contains(&max_old), "the promoted Math.max is kept");
            assert_eq!(ns(), ns_old, "the realm cell still names the promoted Math");
            assert_eq!(
                max(ns_old),
                max_old,
                "Math still holds the promoted Math.max"
            );
            let fp = crate::closure::shape::FUNCTION_PROTOTYPE_PTR
                .load(std::sync::atomic::Ordering::Acquire) as usize;
            assert_eq!(
                crate::object::js_object_get_prototype_of(crate::value::js_nanbox_pointer(
                    max_old as i64
                ))
                .to_bits(),
                crate::value::POINTER_TAG | fp as u64,
                "Math.max's [[Prototype]] is Function.prototype"
            );
            let r = crate::object::builtin_proto::complete_call(
                crate::value::js_nanbox_pointer(ns_old as i64),
                b"max",
                &[1.0, 2.0],
            );
            assert_eq!(r, 2.0, "Math.max(1, 2) === 2");
            let stats = verify_old_to_young_edges_covered();
            assert_eq!(
                stats.missing_edges, 0,
                "an old-to-young edge is unremembered"
            );
            drop(Box::from_raw(chain_root));
            drop(Box::from_raw(marker_root));
        })
        .expect("spawn Math promotion fixture thread")
        .join()
        .expect("Math promotion fixture thread must not panic");
}
