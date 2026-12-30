use super::*;
use crate::value::js_nanbox_pointer;

extern "C" fn cleanup(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn registry() -> f64 {
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
    js_nanbox_pointer(js_finreg_new(js_nanbox_pointer(callback as i64)) as i64)
}

fn object() -> f64 {
    js_nanbox_pointer(js_object_alloc(0, 0) as i64)
}

fn cells(registry: f64) -> usize {
    finreg_cells(registry).unwrap().1
}

fn has_index(registry: f64) -> bool {
    !index_of(object_ptr(registry)).is_null()
}

#[test]
fn unregister_visits_the_records_of_its_token_only() {
    const OBJECTS: usize = 2_000;
    let scope = crate::gc::RuntimeHandleScope::new();
    let registry = scope.root_nanbox_f64(registry());
    let tokens: crate::gc::RootedSlice<'_> = (0..OBJECTS)
        .map(|_| scope.root_nanbox_f64(object()))
        .collect();
    for (i, token) in tokens.iter().enumerate() {
        let token = token.get_nanbox_f64();
        js_finreg_register(registry.get_nanbox_f64(), token, i as f64, token);
    }
    assert!(!has_index(registry.get_nanbox_f64()), "no unregister yet");
    VISITS.with(|visits| visits.set(0));
    for token in &tokens {
        let gone = js_finreg_unregister(registry.get_nanbox_f64(), token.get_nanbox_f64());
        assert_eq!(gone.to_bits(), TAG_TRUE);
        let again = js_finreg_unregister(registry.get_nanbox_f64(), token.get_nanbox_f64());
        assert_eq!(again.to_bits(), TAG_FALSE);
    }
    assert!(VISITS.with(|visits| visits.get()) <= OBJECTS);
    assert_eq!(cells(registry.get_nanbox_f64()), 0);
}

#[test]
fn a_token_keeps_all_its_records_across_moves_and_rebuilds() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut held = crate::gc::RootedSlice::new();
    held.push(scope.root_nanbox_f64(registry()));
    let registry = &held[0];
    let targets: crate::gc::RootedSlice =
        (0..300).map(|_| scope.root_nanbox_f64(object())).collect();
    let tokens: crate::gc::RootedSlice = (0..3).map(|_| scope.root_nanbox_f64(object())).collect();
    let register = |i: usize| {
        js_finreg_register(
            registry.get_nanbox_f64(),
            targets[i].get_nanbox_f64(),
            i as f64,
            tokens[i % 3].get_nanbox_f64(),
        );
    };
    let unregister = |i: usize| {
        js_finreg_unregister(registry.get_nanbox_f64(), tokens[i].get_nanbox_f64()).to_bits()
    };
    (0..200).for_each(register);
    let stranger = object();
    assert_eq!(
        js_finreg_unregister(registry.get_nanbox_f64(), stranger).to_bits(),
        TAG_FALSE
    );
    assert!(has_index(registry.get_nanbox_f64()));
    crate::gc::gc_collect_minor();
    // Registered after the index was built, and after its tokens moved.
    (200..300).for_each(register);
    assert_eq!(unregister(0), TAG_TRUE);
    assert_eq!(unregister(0), TAG_FALSE);
    crate::gc::js_gc_collect();
    assert_eq!(unregister(1), TAG_TRUE);
    assert_eq!(cells(registry.get_nanbox_f64()), 100, "the third token's");
    assert!(has_index(registry.get_nanbox_f64()), "the rebuild keeps it");
    register(2);
    assert_eq!(unregister(2), TAG_TRUE);
    assert_eq!(cells(registry.get_nanbox_f64()), 0);
    assert!(!has_index(registry.get_nanbox_f64()), "too small for one");
}

/// Overwrites what returned frames left below this one: the scan reads stack
/// words, and a frame that reuses the space without writing it would show them.
#[inline(never)]
fn erase_dead_stack() {
    std::hint::black_box(&mut [0u64; 4096]);
}

#[test]
fn a_dead_token_leaves_the_index() {
    crate::pheap::scan::test_force_scan();
    let scope = crate::gc::RuntimeHandleScope::new();
    let registry = scope.root_nanbox_f64(registry());
    let targets: crate::gc::RootedSlice<'_> =
        (0..100).map(|_| scope.root_nanbox_f64(object())).collect();
    // The tokens are born, used and forgotten in a frame that has returned.
    #[inline(never)]
    fn register(registry: &crate::gc::RuntimeHandle<'_>, targets: &crate::gc::RootedSlice<'_>) {
        for target in targets {
            js_finreg_register(
                registry.get_nanbox_f64(),
                target.get_nanbox_f64(),
                1.0,
                object(),
            );
        }
        js_finreg_unregister(registry.get_nanbox_f64(), object());
    }
    register(&registry, &targets);
    let entries = || {
        let index = index_of(object_ptr(registry.get_nanbox_f64()));
        test_support::weak_occupied_entries(js_array_get_f64(index, MAP))
    };
    assert_eq!(entries(), 100);
    erase_dead_stack();
    crate::gc::js_gc_collect();
    assert_eq!(entries(), 0);
    assert_eq!(cells(registry.get_nanbox_f64()), 100, "the targets live on");
}

#[test]
fn delivered_cells_drop_the_index() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut held = crate::gc::RootedSlice::new();
    held.push(scope.root_nanbox_f64(registry()));
    held.push(scope.root_nanbox_f64(object()));
    let (registry, token) = (&held[0], &held[1]);
    let kept: crate::gc::RootedSlice = (0..50).map(|_| scope.root_nanbox_f64(object())).collect();
    let register = |target: f64| {
        js_finreg_register(
            registry.get_nanbox_f64(),
            target,
            1.0,
            token.get_nanbox_f64(),
        )
    };
    for target in kept.iter() {
        register(target.get_nanbox_f64());
    }
    js_finreg_unregister(registry.get_nanbox_f64(), object());
    assert!(has_index(registry.get_nanbox_f64()));
    // One token that outlives many targets must not keep their records.
    (0..20).for_each(|_| {
        register(object());
    });
    crate::gc::js_gc_collect();
    run_finalization_cleanup_job(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        registry.get_nanbox_f64(),
    );
    assert!(!has_index(registry.get_nanbox_f64()));
    let gone = js_finreg_unregister(registry.get_nanbox_f64(), token.get_nanbox_f64());
    assert_eq!(gone.to_bits(), TAG_TRUE);
    assert_eq!(cells(registry.get_nanbox_f64()), 0);
    PENDING_FINALIZATION_JOBS.with(|jobs| jobs.borrow_mut().clear());
}
