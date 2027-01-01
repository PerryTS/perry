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

    handle_kind_checks(base);
}

/// The native handle is the word itself and has no kind to check.
#[cfg(not(target_arch = "wasm32"))]
fn handle_kind_checks(_: usize) {}

#[cfg(target_arch = "wasm32")]
fn handle_kind_checks(base: usize) {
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
            *self.0.get_mut() = None;
            assert_eq!(runtime_handle_stack().len(), 0);
            eprintln!("{ATTEMPT}");
            // A list names its buffer on the released stack.
            let scope = RuntimeHandleScope::new();
            let mut list = crate::gc::RootedSlice::new();
            list.push(scope.root_nanbox_f64(1.0));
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
        let mut list = crate::gc::RootedSlice::new();
        list.push(root.dup());
        assert!(!crate::tls_hot::hot().runtime_handle_stack.get().is_null());
        drop((list, root));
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
    let valid = ValidPointerSet::new();
    let cell = std::cell::UnsafeCell::new(f64::from_bits(POINTER_TAG | nursery as u64));
    let before = RuntimeHandleScope::active_len_for_tests();
    let scope = RuntimeHandleScope::new();
    let root = unsafe { scope.root_nanbox_cell(&cell) };
    scan_runtime_handle_roots_mut(&mut RuntimeRootVisitor::for_mark(&valid));
    let header = unsafe { header_from_user_ptr(nursery) };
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

/// Births for the tests below, in a frame that is gone when the collections
/// run: the only name of each kept value is a word of `keep`. The addresses
/// come back complemented, so that no word of the test names a value.
#[cfg(not(target_arch = "wasm32"))]
#[inline(never)]
fn born_into<'scope>(
    scope: &'scope RuntimeHandleScope,
    keep: &mut crate::gc::RootedSlice<'scope>,
) -> ([usize; 4], usize) {
    let object = crate::object::js_object_alloc(0, 1);
    keep.push(scope.root_raw_mut_ptr(object));
    let string = crate::string::js_string_from_bytes(b"a string on the heap".as_ptr(), 20);
    keep.push(scope.root_string_ptr(string));
    let malloc = crate::gc::gc_malloc(64, GC_TYPE_OBJECT);
    // SAFETY: 64 fresh bytes.
    unsafe { malloc.write_bytes(0, 64) };
    keep.push(scope.root_raw_mut_ptr(malloc));
    let boxed = crate::object::js_object_alloc(0, 1);
    keep.push(scope.root_nanbox_f64(crate::value::js_nanbox_pointer(boxed as i64)));
    let dropped = crate::object::js_object_alloc(0, 1);
    (
        [
            !(object as usize),
            !(string as usize),
            !(malloc as usize),
            !(boxed as usize),
        ],
        !(dropped as usize),
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[inline(never)]
fn alive(hidden: usize) -> bool {
    crate::gc::mark::heap_objects().contains(&!hidden)
}

#[cfg(not(target_arch = "wasm32"))]
const HELD: [&str; 4] = [
    "raw object",
    "raw string",
    "raw malloc object",
    "boxed object",
];

/// A handle made from a raw pointer holds an untagged address. Held only by a
/// `RootedSlice`, with the stack scan reading no word, it keeps its value
/// through a young and a full collection, as the same word in a local would.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_raw_pointer_handle_held_only_by_a_rooted_slice_survives_young_and_full_collections() {
    let scope = RuntimeHandleScope::new();
    let mut keep = crate::gc::RootedSlice::new();
    let (held, dropped) = born_into(&scope, &mut keep);
    crate::pheap::scan::test_blind_scan();
    assert!(held.iter().all(|&at| alive(at)) && alive(dropped));

    let mut lost = Vec::new();
    crate::gc::gc_collect_minor();
    for (name, &at) in HELD.iter().zip(&held) {
        if !alive(at) {
            lost.push(format!("{name}: young"));
        }
    }
    crate::gc::js_gc_collect();
    for (name, &at) in HELD.iter().zip(&held) {
        if !alive(at) {
            lost.push(format!("{name}: full"));
        }
    }
    assert!(lost.is_empty(), "lost: {lost:?}");
    // The premise: nothing but the slice kept them.
    assert!(!alive(dropped), "an object no handle holds is collected");
    drop(keep);
    crate::gc::js_gc_collect();
    assert!(!alive(held[0]), "the slice was the only name");
}

/// A list of no values makes no entry of the handle stack. It still roots what
/// is pushed onto it later.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_empty_rooted_slice_has_no_entry_until_a_value_is_pushed() {
    let scope = RuntimeHandleScope::new();
    let before = RuntimeHandleScope::active_len_for_tests();
    let words = scope.root_nanbox_f64_slice(&[]);
    let mut list: crate::gc::RootedSlice<'_> = std::iter::empty().collect();
    assert!(words.is_empty() && list.is_empty());
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);

    let (held, dropped) = born_into(&scope, &mut list);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before + 1);
    crate::pheap::scan::test_blind_scan();
    crate::gc::gc_collect_minor();
    crate::gc::js_gc_collect();
    assert!(held.iter().all(|&at| alive(at)));
    assert!(!alive(dropped), "an object no handle holds is collected");
    drop((words, list));
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);
}

/// A buffer of values on the Rust heap roots them while it is held, a value
/// stored into it later included, and no longer.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_held_heap_buffer_roots_its_words_until_the_guard_is_dropped() {
    #[inline(never)]
    fn object_into(cell: &std::cell::UnsafeCell<f64>) -> usize {
        let object = crate::object::js_object_alloc(0, 1);
        // SAFETY: nothing else reads the cell now.
        unsafe { *cell.get() = crate::value::js_nanbox_pointer(object as i64) };
        !(object as usize)
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let cells: Vec<_> = (0..2)
        .map(|_| std::cell::UnsafeCell::new(undefined))
        .collect();
    let scope = RuntimeHandleScope::new();
    let before = RuntimeHandleScope::active_len_for_tests();
    let first = object_into(&cells[0]);
    // SAFETY: `cells` outlives the guard.
    let guard = unsafe { scope.root_cells(&cells) };
    let later = object_into(&cells[1]);
    crate::pheap::scan::test_blind_scan();
    crate::gc::gc_collect_minor();
    crate::gc::js_gc_collect();
    assert!(alive(first) && alive(later));
    drop(guard);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);
    crate::gc::js_gc_collect();
    assert!(!alive(first) && !alive(later));

    // A buffer on this stack is read by the scan: nothing is named for it.
    let local = [std::cell::UnsafeCell::new(undefined)];
    let _guard = unsafe { scope.root_cells(&local) };
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);
}

/// Nobody reads the handle again: its value lives until the handle is dropped.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_handle_roots_its_value_until_it_is_dropped() {
    #[inline(never)]
    fn born<'s>(scope: &'s RuntimeHandleScope, at: &mut usize) -> RuntimeHandle<'s> {
        let object = crate::object::js_object_alloc(0, 1);
        *at = !(object as usize);
        scope.root_raw_mut_ptr(object)
    }
    crate::pheap::scan::test_force_scan();
    let scope = RuntimeHandleScope::new();
    let mut at = 0;
    let handle = born(&scope, &mut at);
    // The planted fault: the handle's word is gone, so nothing else may keep
    // the value.
    if std::env::var_os("PERRY_HELD_WORD_SABOTAGE").is_some() {
        handle.set_nanbox_u64(0);
    }
    // What `born` left below this frame names nothing.
    crate::gc::cycle::scrub_dead_stack_below();
    crate::gc::gc_collect_minor();
    crate::gc::js_gc_collect();
    assert!(alive(at));
    drop(handle);
}

/// A list of values roots its elements while it is filled, after it was
/// returned, and while it is consumed by value.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_held_list_roots_its_values_until_it_is_consumed() {
    #[inline(never)]
    fn list(at: &mut Vec<usize>) -> crate::gc::HeldValues {
        (0..3)
            .map(|_| {
                // The elements so far are named only by the list.
                crate::gc::js_gc_collect();
                let object = crate::object::js_object_alloc(0, 1);
                at.push(!(object as usize));
                crate::value::js_nanbox_pointer(object as i64)
            })
            .collect()
    }
    let before = RuntimeHandleScope::active_len_for_tests();
    crate::pheap::scan::test_blind_scan();
    let mut at = Vec::new();
    let values = list(&mut at);
    crate::gc::js_gc_collect();
    assert!(at.iter().all(|&at| alive(at)), "a returned list holds them");
    let mut values = values.into_iter();
    assert!(values.next().is_some());
    crate::gc::js_gc_collect();
    assert!(at.iter().all(|&at| alive(at)), "a partly read one too");
    drop(values);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), before);
    crate::gc::js_gc_collect();
    assert!(!at.iter().any(|&at| alive(at)));
}

/// Collects, then tells how many of its first arguments (strings) still are
/// what the caller wrote: `0`, `1`, ...
#[cfg(not(target_arch = "wasm32"))]
unsafe extern "C" fn collect_then_count_whole_args(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    crate::gc::js_gc_collect();
    let whole = (0..len).filter(|&i| {
        let word = unsafe { *args.add(i) }.to_bits();
        alive(!((word & crate::value::POINTER_MASK) as usize))
    });
    whole.count() as f64
}

/// `count` long strings that only the returned array names.
#[cfg(not(target_arch = "wasm32"))]
#[inline(never)]
fn array_of_fresh_strings(count: u32) -> i64 {
    let values: crate::gc::HeldValues = (0..count)
        .map(|i| {
            let text = format!("an argument on the garbage collected heap, number {i}");
            let text = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
            crate::value::js_nanbox_string(text as i64)
        })
        .collect();
    let mut array = crate::array::js_array_alloc(count);
    for &value in &values {
        array = crate::array::js_array_push_f64(array, value);
    }
    array as i64
}

/// A call with more than 16 spread arguments passes a copy on the Rust heap.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_wide_spread_call_holds_its_arguments() {
    crate::pheap::scan::test_blind_scan();
    let mut held = crate::gc::HeldValues::new();
    let info = crate::fn_info!(native_args collect_then_count_whole_args, 0);
    let callee = crate::closure::js_closure_alloc(info, 0);
    held.push(crate::value::js_nanbox_pointer(callee as i64));
    let spread = array_of_fresh_strings(20);
    let whole = unsafe {
        crate::closure::js_closure_call_apply_with_spread(
            held[0],
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
            spread,
        )
    };
    assert_eq!(whole, 20.0);
}

/// `receiver.method(...spread)` reads the array out and passes a copy.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_method_call_by_array_holds_its_arguments() {
    crate::pheap::scan::test_blind_scan();
    let mut held = crate::gc::HeldValues::new();
    let object = crate::object::js_object_alloc(0, 1);
    held.push(crate::value::js_nanbox_pointer(object as i64));
    let info = crate::fn_info!(native_args collect_then_count_whole_args, 0);
    let callee = crate::closure::js_closure_alloc(info, 0);
    held.push(crate::value::js_nanbox_pointer(callee as i64));
    let key = crate::string::js_string_from_bytes(b"method".as_ptr(), 6);
    crate::object::js_object_set_field_by_name(object, key, held[1]);
    let spread = array_of_fresh_strings(3);
    let whole = unsafe {
        crate::object::js_native_call_method_apply(held[0], b"method".as_ptr().cast(), 6, spread)
    };
    assert_eq!(whole, 3.0);
}

/// A bound function that is a temporary leaves its arguments to the copy.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_wide_bound_call_holds_its_bound_arguments() {
    crate::pheap::scan::test_blind_scan();
    let mut held = crate::gc::HeldValues::new();
    let info = crate::fn_info!(native_args collect_then_count_whole_args, 0);
    let callee = crate::closure::js_closure_alloc(info, 0);
    held.push(crate::value::js_nanbox_pointer(callee as i64));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let bound = {
        let array = array_of_fresh_strings(3);
        let mut operands: crate::gc::HeldValues = std::iter::once(undefined).collect();
        let array = array as *const crate::array::ArrayHeader;
        operands.extend((0..3).map(|i| crate::array::js_array_get_f64(array, i)));
        unsafe { crate::closure::js_function_bind(held[0], operands.as_ptr(), operands.len()) }
    };
    let rest = [undefined; 14];
    let bound = crate::value::js_nanbox_get_pointer(bound) as *const crate::closure::ClosureHeader;
    let whole = unsafe { crate::closure::dispatch_bound_function(bound, &rest) };
    assert_eq!(whole, 3.0);
}
