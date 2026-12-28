use super::*;

// It counts a scope's entries and writes an entry through its handle: where
// the stack is scanned a scope has no entries and a handle is a copy.
#[cfg(target_arch = "wasm32")]
#[test]
fn borrowed_ffi_dispatch_keeps_one_root_and_leaves_exit_to_its_owner() {
    let base = js_ffi_root_scope_enter();
    let index = js_ffi_root_push_nanbox(13.0f64.to_bits());
    {
        let view = unsafe { RuntimeHandleScope::borrow_ffi(base) };
        let root = unsafe { view.ffi_nanbox_handle(index) };
        assert_eq!(RuntimeHandleScope::active_len_for_tests(), base + 1);
        {
            let nested = RuntimeHandleScope::new();
            for i in 0..257 {
                nested.root_nanbox_f64(i as f64);
            }
            root.set_nanbox_f64(31.0);
        }
        assert_eq!(js_ffi_root_get_nanbox(index), 31.0f64.to_bits());
        view.root_nanbox_f64(17.0);
    }
    // Dropping the borrowed view cannot truncate either the binding's roots
    // or the arguments/listener roots added while delivering its event.
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), base + 2);
    assert_eq!(js_ffi_root_get_nanbox(index), 31.0f64.to_bits());
    js_ffi_root_scope_exit(base);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), base);
}

// Fields of the real scope: the wasm handle mechanism.
#[cfg(target_arch = "wasm32")]
#[test]
fn heap_word_iterator_reads_refreshed_slots_after_stack_growth() {
    let scope = RuntimeHandleScope::new();
    let _unrelated = scope.root_nanbox_f64(19.0);
    let start = RuntimeHandleScope::active_len_for_tests();
    let input = [11.0f64.to_bits(), 12.0f64.to_bits()];
    let rooted = scope.root_nanbox_u64_slice_iter(&input);
    assert_eq!(rooted.len(), 2);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), start + 2);
    let capacity = RuntimeHandleScope::capacity_for_tests();
    {
        let nested = RuntimeHandleScope::new();
        for i in 0..=capacity {
            nested.root_nanbox_f64(i as f64);
        }
        assert!(RuntimeHandleScope::capacity_for_tests() > capacity);
        for (offset, value) in [21.0f64, 22.0].into_iter().enumerate() {
            RuntimeHandle {
                index: start + offset,
                stack: scope.stack,
                _scope: PhantomData,
            }
            .set_nanbox_u64(value.to_bits());
        }
    }
    assert_eq!(
        rooted.collect::<Vec<_>>(),
        vec![21.0f64.to_bits(), 22.0f64.to_bits()]
    );
    assert_eq!(scope.root_nanbox_u64_slice_iter(&[]).len(), 0);
}

// Fields of the real scope: the wasm handle mechanism.
#[cfg(target_arch = "wasm32")]
#[test]
fn copy_visitor_can_read_update_and_grow_the_handle_stack() {
    let scope = RuntimeHandleScope::new();
    let first = scope.root_nanbox_f64(11.0);
    let second = scope.root_nanbox_f64(12.0);
    let count = runtime_handle_stack().capacity() + 1;
    let mut visits = 0;
    let mut callback = |value| {
        visits += 1;
        if value == 11.0 {
            first.set_nanbox_f64(21.0);
            let nested = RuntimeHandleScope::new();
            for i in 0..count {
                let _ = nested.root_nanbox_f64(i as f64);
            }
            assert_eq!(second.get_nanbox_f64(), 12.0);
        }
    };
    scan_runtime_handle_roots_mut(&mut RuntimeRootVisitor::for_copy(&mut callback));
    assert_eq!(visits, 2);
    assert_eq!(
        first.get_nanbox_f64(),
        21.0,
        "a non-rewriting visit must not undo callback updates"
    );
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), scope.base + 2);
}

#[test]
fn ffi_indices_and_kind_checks_survive_growth_and_restore() {
    let base = js_ffi_root_scope_enter();
    let nanbox = js_ffi_root_push_nanbox(13.0f64.to_bits());
    let heap_word = js_ffi_root_push_heap_addr(0);
    for i in 0..257 {
        js_ffi_root_push_nanbox((i as f64).to_bits());
    }
    assert_eq!(js_ffi_root_get_nanbox(nanbox), 13.0f64.to_bits());
    assert_eq!(js_ffi_root_get_heap_addr(heap_word), 0);
    assert_eq!(js_ffi_root_get_heap_addr(nanbox), 0);
    assert_eq!(js_ffi_root_get_nanbox(heap_word), 0);
    js_ffi_root_scope_exit(usize::MAX);
    assert_eq!(js_ffi_root_scope_enter(), base + 259);
    js_ffi_root_scope_exit(base);
    assert_eq!(js_ffi_root_scope_enter(), base);
    assert_eq!(js_ffi_root_get_nanbox(nanbox), 0);

    let scope = RuntimeHandleScope::new();
    let root = scope.root_raw_mut_ptr(std::ptr::null_mut::<u8>());
    assert!(
        crate::test_support::child_unwind(std::panic::AssertUnwindSafe(|| {
            root.get_nanbox_u64()
        }))
        .is_err()
    );
    js_ffi_root_scope_exit(base);
    assert!(
        crate::test_support::child_unwind(std::panic::AssertUnwindSafe(|| {
            root.get_nanbox_f64()
        }))
        .is_err()
    );
}

#[test]
#[cfg(not(any(target_os = "android", target_env = "ohos")))]
fn handle_storage_teardown_clears_cache_before_late_scope_drop() {
    const CHILD: &str = "PERRY_HANDLE_STORAGE_TEARDOWN_CHILD";
    const ATTEMPT: &str = "handle storage released; attempting resurrection";
    const RESURRECTED: &str = "released TLS storage was resurrected";
    if std::env::var_os(CHILD).is_none() {
        let output = crate::test_support::this_test_process()
            .env(CHILD, "1")
            .output()
            .expect("spawn the TLS teardown witness");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(ATTEMPT),
            "teardown assertions did not finish: {stderr}"
        );
        assert!(
            !stderr.contains(RESURRECTED),
            "released TLS storage must reject resurrection: {stderr}"
        );
        let terminated = crate::test_support::died_of_abort(output.status);
        #[cfg(target_os = "macos")]
        let terminated = {
            use std::os::unix::process::ExitStatusExt;
            terminated || output.status.signal() == Some(libc::SIGTRAP)
        };
        assert!(
            terminated,
            "unexpected TLS panic termination: {}",
            output.status
        );
        return;
    }
    struct LateScope(RefCell<Option<RuntimeHandleScope>>);
    impl Drop for LateScope {
        fn drop(&mut self) {
            assert_eq!(runtime_handle_stack().len(), 0);
            assert_eq!(runtime_handle_stack().capacity(), 0);
            assert!(crate::tls_hot::hot().runtime_handle_stack.get().is_null());
            drop(self.0.get_mut().take());
            assert_eq!(runtime_handle_stack().len(), 0);
            eprintln!("{ATTEMPT}");
            let scope = RuntimeHandleScope::new();
            let _ = scope.root_nanbox_f64(1.0);
            panic!("{RESURRECTED}");
        }
    }
    thread_local! {
        static BEFORE_BUFFER: LateScope = const { LateScope(RefCell::new(None)) };
    }
    std::thread::spawn(|| {
        BEFORE_BUFFER.with(|_| {});
        let scope = RuntimeHandleScope::new();
        let root = scope.root_nanbox_f64(7.0);
        assert_eq!(root.get_nanbox_f64(), 7.0);
        assert!(!crate::tls_hot::hot().runtime_handle_stack.get().is_null());
        BEFORE_BUFFER.with(|late| *late.0.borrow_mut() = Some(scope));
    })
    .join()
    .expect("handle teardown thread");
}

#[cfg(any(target_os = "android", target_env = "ohos"))]
#[test]
fn late_scope_drop_resolves_os_tls_without_retaining_its_address() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static DROPPED: AtomicBool = AtomicBool::new(false);
    struct LateScope(RefCell<Option<RuntimeHandleScope>>);
    impl Drop for LateScope {
        fn drop(&mut self) {
            drop(self.0.get_mut().take());
            DROPPED.store(true, Ordering::SeqCst);
        }
    }
    thread_local! {
        static BEFORE_BUFFER: LateScope = const { LateScope(RefCell::new(None)) };
    }
    std::thread::spawn(|| {
        BEFORE_BUFFER.with(|_| {});
        let scope = RuntimeHandleScope::new();
        let root = scope.root_nanbox_f64(7.0);
        assert_eq!(root.get_nanbox_f64(), 7.0);
        BEFORE_BUFFER.with(|late| *late.0.borrow_mut() = Some(scope));
    })
    .join()
    .expect("late OS-TLS scope thread");
    assert!(DROPPED.load(Ordering::SeqCst));
}

// Real handle scopes exist only where the collector does not scan the stack.
#[cfg(target_arch = "wasm32")]
#[test]
fn native_argument_cells_are_marked_and_rewritten_in_place() {
    let nursery = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid = build_valid_pointer_set();
    let cell = std::cell::UnsafeCell::new(f64::from_bits(POINTER_TAG | nursery as u64));
    let before = RuntimeHandleScope::active_len_for_tests();
    let scope = RuntimeHandleScope::new();
    let root = unsafe { scope.root_nanbox_cell(&cell) };
    scan_runtime_handle_roots_mut(&mut RuntimeRootVisitor::for_mark(&valid));
    let header = unsafe { header_from_user_ptr(nursery) as *mut GcHeader };
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(header)), 0);
    }
    let expected = POINTER_TAG | nursery as u64;
    assert_eq!(unsafe { (*cell.get()).to_bits() }, expected);
    assert_eq!(root.get_nanbox_u64(), expected);
    root.set_nanbox_u64(43.0f64.to_bits());
    assert_eq!(unsafe { *cell.get() }, 43.0);
    drop(scope);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);
}

/// Births for the test below, in a frame that is gone when the collections
/// run: the only name of each kept object is a word of `keep`.
#[cfg(not(target_arch = "wasm32"))]
#[inline(never)]
fn born_into<'scope>(
    scope: &'scope RuntimeHandleScope,
    keep: &mut crate::gc::RootedSlice<'scope>,
) -> [usize; 3] {
    let raw = crate::object::js_object_alloc(0, 1);
    keep.push(scope.root_raw_mut_ptr(raw));
    let boxed = crate::object::js_object_alloc(0, 1);
    keep.push(scope.root_nanbox_f64(crate::value::js_nanbox_pointer(boxed as i64)));
    let dropped = crate::object::js_object_alloc(0, 1);
    [raw as usize, boxed as usize, dropped as usize]
}

/// A handle made from a raw pointer holds an untagged address. Held only by a
/// `RootedSlice`, with the stack scan reading no word, it keeps its object
/// through a young and a full collection, as the same word in a local would.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_raw_pointer_handle_held_only_by_a_rooted_slice_survives_young_and_full_collections() {
    use crate::gc::mark::heap_objects;
    let scope = RuntimeHandleScope::new();
    let mut keep = crate::gc::RootedSlice::new();
    let [raw, boxed, dropped] = born_into(&scope, &mut keep);
    // This frame still holds the addresses as numbers: the scan reads no word.
    crate::pheap::scan::test_blind_scan();
    assert!(heap_objects().contains(&raw) && heap_objects().contains(&dropped));

    crate::gc::gc_collect_minor();
    assert!(
        heap_objects().contains(&raw),
        "raw-pointer handle, young collection"
    );
    assert!(
        heap_objects().contains(&boxed),
        "boxed handle, young collection"
    );
    assert_eq!(keep[0].get_raw_mut_ptr::<u8>() as usize, raw);

    crate::gc::js_gc_collect();
    assert!(
        heap_objects().contains(&raw),
        "raw-pointer handle, full collection"
    );
    assert!(
        heap_objects().contains(&boxed),
        "boxed handle, full collection"
    );
    // The premise: nothing but the slice kept them.
    assert!(
        !heap_objects().contains(&dropped),
        "an object no handle holds is collected"
    );

    drop(keep);
    crate::gc::js_gc_collect();
    assert!(
        !heap_objects().contains(&raw),
        "the slice was the only name"
    );
}
