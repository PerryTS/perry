//! SW2: the host finalizer's re-entrancy contract. The host may run
//! `perry_gc_finalize_object` at any host allocation, inside a no-collect
//! region, after other dead objects of the cycle were reclaimed.
use super::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

unsafe extern "C" fn count_drop(resource: *mut c_void, _: *mut c_void) {
    (*(resource as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
}

/// An owned native handle on the runtime heap whose drop counts into `drops`.
fn counting_handle(drops: &'static AtomicUsize) -> *mut crate::native_handle::NativeHandleHeader {
    let value = crate::native_handle::js_native_handle_new_owned(
        drops as *const AtomicUsize as i64,
        7,
        0,
        0,
        count_drop as *mut c_void,
        b"sw2".as_ptr(),
        3,
    );
    let handle = crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::native_handle::NativeHandleHeader>()
        as *mut crate::native_handle::NativeHandleHeader;
    assert!(!handle.is_null());
    handle
}

#[test]
fn host_finalize_inside_a_no_collect_region_defers_the_native_drop() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    let handle = counting_handle(&DROPS);
    {
        let _region = GcSuppressScope::new();
        assert!(gc_is_suppressed());
        unsafe {
            super::types::gc_type_finalize_host_payload(GC_TYPE_NATIVE_HANDLE, handle.cast())
        };
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "a native drop ran inside a no-collect region"
        );
        assert_eq!(crate::native_handle::deferred_release_count(), 1);
        assert_ne!(
            unsafe { (*handle).finalized },
            0,
            "the cell is finalized at once"
        );
    }
    assert!(crate::native_handle::drain_deferred_releases());
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the drained queue runs the drop once"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
    // Exactly once: a second finalize of the same cell owes nothing.
    unsafe { super::types::gc_type_finalize_host_payload(GC_TYPE_NATIVE_HANDLE, handle.cast()) };
    assert!(!crate::native_handle::drain_deferred_releases());
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
}

// Mirrors HostGC; a test-only host heap: zeroed, never freed.
thread_local! {
    static OWNED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}
unsafe extern "C" fn allocate(size: usize, align: usize, _kind: u8) -> *mut u8 {
    let align = align.max(GC_HEADER_SIZE).max(16);
    let layout = std::alloc::Layout::from_size_align(size + align, align).unwrap();
    let base = std::alloc::alloc_zeroed(layout);
    assert!(!base.is_null());
    let payload = base.add(align);
    OWNED.with(|owned| owned.borrow_mut().insert(payload as usize));
    payload
}
unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
    unreachable!("no relocation in this test")
}
unsafe extern "C" fn collect() -> u64 {
    0
}
unsafe extern "C" fn owns(addr: usize) -> u32 {
    OWNED.with(|owned| u32::from(owned.borrow().contains(&addr)))
}
unsafe extern "C" fn note(_: u32, _: usize) -> u32 {
    1
}
unsafe extern "C" fn safepoint() -> u32 {
    1
}
unsafe extern "C" fn live() -> usize {
    0
}

/// The drain point is the existing runtime poll: blocked inside a region,
/// run at the first poll after it.
#[test]
fn runtime_poll_drains_deferred_drops_only_outside_regions() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    // Runtime state and the handle live on the runtime heap, published
    // before the host is installed, as in the renderer.
    let _ = crate::object::js_object_alloc(0, 0);
    let _ = crate::object::js_get_global_this_builtin_value(b"Object".as_ptr(), 6);
    let handle = counting_handle(&DROPS);
    crate::string::reset_native_program_atom_directory();
    unsafe { std::env::set_var("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION", "1") };
    let table = HostGC {
        version: 2,
        size: std::mem::size_of::<HostGC>() as u32,
        allocate,
        reallocate,
        collect,
        owns_payload: owns,
    };
    assert_eq!(unsafe { perry_gc_set_host(&table) }, 1);
    let bytes_table = HostExternalBytesV1 {
        version: 1,
        size: std::mem::size_of::<HostExternalBytesV1>() as u32,
        note,
        safepoint,
        live_bytes: live,
    };
    assert_eq!(
        unsafe { perry_gc_set_host_external_bytes_v1(&bytes_table) },
        1
    );
    {
        let _region = GcSuppressScope::new();
        unsafe {
            super::types::gc_type_finalize_host_payload(GC_TYPE_NATIVE_HANDLE, handle.cast())
        };
        crate::gc::gc_runtime_safepoint_poll();
        assert_eq!(
            DROPS.load(Ordering::SeqCst),
            0,
            "a poll inside a region ran a native drop"
        );
        assert_eq!(crate::native_handle::deferred_release_count(), 1);
    }
    crate::gc::gc_runtime_safepoint_poll();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the first poll outside the region drains"
    );
    assert_eq!(crate::native_handle::deferred_release_count(), 0);
}

/// A dead Promise's host finalize does not reach its async resource state:
/// that is another heap object, which a lazy sweep may already have reclaimed
/// and reused. The state's own finalizer delivers the destroy notification.
#[test]
fn host_finalize_of_a_promise_leaves_its_resource_state_alone() {
    crate::async_hook_slots::install();
    let promise = crate::promise::js_promise_new();
    let ids = crate::async_hooks::init_resource(
        "PROMISE",
        crate::value::js_nanbox_pointer(promise as i64),
        true,
    );
    assert!(crate::async_hooks::resource_state::get(ids.async_id).is_some());
    unsafe { (*promise).async_id = ids.async_id };
    assert!(!crate::async_hooks::gc_destroy_work_pending());
    unsafe { super::types::gc_type_finalize_host_payload(GC_TYPE_PROMISE, promise.cast()) };
    assert!(
        !crate::async_hooks::gc_destroy_work_pending(),
        "the dead promise's finalizer reached its resource state"
    );
    let state = crate::async_hooks::resource_state::get(ids.async_id).expect("state still live");
    unsafe { crate::async_hooks::resource_state::finalize(state, true) };
    assert!(
        crate::async_hooks::gc_destroy_work_pending(),
        "the state's own finalizer queues the promise's destroy notification"
    );
}

/// The ABI word the host reads once at heap registration, by symbol.
#[test]
fn reentrant_finalize_abi_word_is_exported() {
    unsafe extern "C" {
        #[link_name = "perry_gc_host_finalize_reentrant_v1"]
        fn reentrant_v1() -> u32;
    }
    assert_eq!(unsafe { reentrant_v1() }, 1);
}

/// A `gc()` a lifecycle hook asked for reaches the host at the first poll
/// after the window, once.
#[test]
fn host_poll_runs_the_collection_a_hook_window_owed() {
    thread_local! {
        static COLLECTIONS: Cell<usize> = const { Cell::new(0) };
    }
    unsafe extern "C" fn counted_collect() -> u64 {
        COLLECTIONS.with(|count| count.set(count.get() + 1));
        // The post-trace state `host_collect` requires of a real host.
        EPOCH.with(|epoch| epoch.set(epoch.get() + 1));
        PHASE.with(|phase| phase.set(2));
        0
    }
    let _ = crate::object::js_object_alloc(0, 0);
    crate::string::reset_native_program_atom_directory();
    unsafe { std::env::set_var("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION", "1") };
    let table = HostGC {
        version: 2,
        size: std::mem::size_of::<HostGC>() as u32,
        allocate,
        reallocate,
        collect: counted_collect,
        owns_payload: owns,
    };
    assert_eq!(unsafe { perry_gc_set_host(&table) }, 1);
    crate::gc::set_safepoint_pending(false);

    HookWindow::run(js_gc_collect, || ());
    assert_eq!(COLLECTIONS.with(Cell::get), 0, "the window is no safepoint");
    assert!(GC_SAFEPOINT_PENDING.with(Cell::get));

    crate::gc::gc_runtime_safepoint_poll();
    assert_eq!(COLLECTIONS.with(Cell::get), 1);
    assert!(
        !GC_SAFEPOINT_PENDING.with(Cell::get),
        "a host without external bytes must not keep the poll armed"
    );
    crate::gc::gc_runtime_safepoint_poll();
    assert_eq!(COLLECTIONS.with(Cell::get), 1, "it is owed once");
}
