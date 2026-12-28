use super::*;

#[test]
fn test_transient_runtime_handle_slots_mark_and_rewrite() {
    clear_marks();
    clear_mark_seeds();

    let nanbox_f64_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let nanbox_u64_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let raw_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let raw_string_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_STRING);
    let heap_word_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid_ptrs = build_valid_pointer_set();

    let scope = RuntimeHandleScope::new();
    let nanbox_f64 = scope.root_nanbox_f64(f64::from_bits(ptr_bits(nanbox_f64_user as usize)));
    let nanbox_u64 = scope.root_nanbox_u64(string_bits(nanbox_u64_user as usize));
    let raw = scope.root_raw_mut_ptr(raw_user);
    let raw_string = scope.root_string_ptr(raw_string_user as *const crate::StringHeader);
    let heap_word = scope.root_raw_mut_ptr(heap_word_user);

    let mut marker = RuntimeRootVisitor::for_mark(&valid_ptrs);
    scan_runtime_handle_roots_mut(&mut marker);
    unsafe {
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(nanbox_f64_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(nanbox_u64_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(raw_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(raw_string_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(heap_word_user)) & GC_FLAG_MARKED,
            0
        );
    }

    assert_eq!(
        nanbox_f64.get_nanbox_f64().to_bits(),
        ptr_bits(nanbox_f64_user as usize)
    );
    assert_eq!(
        nanbox_u64.get_nanbox_u64(),
        string_bits(nanbox_u64_user as usize)
    );
    assert_eq!(raw.get_raw_mut_ptr::<u8>(), raw_user);
    assert_eq!(
        raw_string.get_raw_const_ptr::<crate::StringHeader>() as *mut u8,
        raw_string_user
    );
    heap_word.with_mut_ptr(|ptr: *mut u8| assert_eq!(ptr, heap_word_user));
}

#[test]
fn test_transient_runtime_handle_scope_drop_removes_roots() {
    clear_marks();
    clear_mark_seeds();

    let user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let header = unsafe { header_from_user_ptr(user) as *mut GcHeader };
    let valid_ptrs = build_valid_pointer_set();

    {
        let scope = RuntimeHandleScope::new();
        let _handle = scope.root_nanbox_u64(ptr_bits(user as usize));
        assert!(RuntimeHandleScope::active_len_for_tests() > 0);
    }
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), 0);

    let mut marker = RuntimeRootVisitor::for_mark(&valid_ptrs);
    scan_runtime_handle_roots_mut(&mut marker);
    unsafe {
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(header)),
            0,
            "dropped handle scopes must not retain transient roots"
        );
    }
}

thread_local! {
    static SPILL_HOOK_FIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Force one copying minor at the spill allocation window, once.
fn spill_force_minor_gc_hook(_obj_ptr: usize) {
    if SPILL_HOOK_FIRED.with(|fired| fired.replace(true)) {
        return;
    }
    let _ = crate::gc::gc_collect_minor();
}

struct SpillSafepointHookGuard {
    previous: Option<crate::object::SpillSafepointHook>,
}

impl SpillSafepointHookGuard {
    fn new() -> Self {
        SPILL_HOOK_FIRED.with(|fired| fired.set(false));
        let previous =
            crate::object::test_set_spill_safepoint_hook(Some(spill_force_minor_gc_hook));
        Self { previous }
    }

    fn assert_fired(&self) {
        assert!(
            SPILL_HOOK_FIRED.with(|fired| fired.get()),
            "the spill allocation window was never entered — this test proves nothing"
        );
    }
}

impl Drop for SpillSafepointHookGuard {
    fn drop(&mut self) {
        crate::object::test_set_spill_safepoint_hook(self.previous);
        SPILL_HOOK_FIRED.with(|fired| fired.set(false));
    }
}
