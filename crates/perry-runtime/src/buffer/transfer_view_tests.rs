use super::*;
use crate::gc::{GC_TYPE_BUFFER, GC_TYPE_BUFFER_DATA_VIEW, GC_TYPE_BUFFER_UINT8ARRAY};

fn boxed(cell: *const BufferHeader) -> f64 {
    crate::value::js_nanbox_pointer(cell as i64)
}

fn cell(value: f64) -> usize {
    crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize
}

fn contents(value: f64) -> Vec<u8> {
    bytes::no_gc(|scope| {
        bytes::bytes(value, scope)
            .map(<[u8]>::to_vec)
            .unwrap_or_default()
    })
}

/// `new Uint8Array(new ArrayBuffer(8), 2, 3)` holding 7, 8, 9.
fn offset_view() -> (f64, usize) {
    let ab = super::super::from::zeroed_array_buffer_storage(8);
    let view = super::super::store::new_view(GC_TYPE_BUFFER_UINT8ARRAY, ab as usize, 2, 3, false);
    bytes::no_gc(|scope| unsafe {
        bytes::bytes_mut(boxed(view), scope)
            .unwrap()
            .copy_from_slice(&[7, 8, 9]);
    });
    (boxed(view), ab as usize)
}

fn type_of(value: f64) -> u8 {
    unsafe { (*super::super::store::header(cell(value))).obj_type & !0x20 }
}

#[test]
fn keeps_offset_length_buffer_length_and_detaches_the_source() {
    let _lock = crate::gc::global_side_table_test_lock();
    let (view, ab) = offset_view();
    let out = transfer_view(view, TransferAs::Same).unwrap();
    assert!(is_detached_buffer(ab));
    assert!(is_detached_buffer(cell(view)));
    assert_eq!(unsafe { super::super::store::length(cell(view)) }, 0);
    assert!(!is_detached_buffer(cell(out)));
    assert_eq!(contents(out), [7, 8, 9]);
    assert_eq!(super::super::view::byte_offset_of(cell(out)), 2);
    let owner = unsafe { super::super::store::owner(cell(out)) };
    assert_ne!(owner, ab);
    assert_eq!(unsafe { super::super::store::owner_byte_length(owner) }, 8);
    assert_eq!(type_of(out), GC_TYPE_BUFFER_UINT8ARRAY);
}

#[test]
fn as_uint8array_counts_bytes_and_same_keeps_the_class() {
    let _lock = crate::gc::global_side_table_test_lock();
    let typed = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_INT16, 3);
    let kind = unsafe { (*super::super::store::header(typed as usize)).obj_type };
    let as_u8 = transfer_view(boxed(typed.cast()), TransferAs::Uint8Array).unwrap();
    assert_eq!(type_of(as_u8), GC_TYPE_BUFFER_UINT8ARRAY);
    assert_eq!(unsafe { super::super::store::length(cell(as_u8)) }, 6);

    let typed = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_INT16, 3);
    let same = transfer_view(boxed(typed.cast()), TransferAs::Same).unwrap();
    assert_eq!(type_of(same), kind & !0x20);
    assert_eq!(unsafe { super::super::store::length(cell(same)) }, 3);

    let node_buffer = bytes::from_slice(bytes::Brand::Buffer, &[0; 4096]);
    if type_of(node_buffer) == GC_TYPE_BUFFER {
        let out = transfer_view(node_buffer, TransferAs::Same).unwrap();
        assert_eq!(type_of(out), GC_TYPE_BUFFER);
    }
    let ab = super::super::from::zeroed_array_buffer_storage(6);
    let dv = super::super::view::alloc_data_view(ab, 1, 4);
    let out = transfer_view(boxed(dv), TransferAs::Same).unwrap();
    assert_eq!(type_of(out), GC_TYPE_BUFFER_DATA_VIEW);
    assert_eq!(super::super::view::byte_offset_of(cell(out)), 1);
    assert!(is_detached_buffer(ab as usize));
}

#[test]
fn refusals_change_nothing() {
    let _lock = crate::gc::global_side_table_test_lock();
    let (view, ab) = offset_view();
    detach_array_buffer(ab);
    assert_eq!(
        transfer_view(view, TransferAs::Same),
        Err(TransferRefusal::Detached)
    );

    let pooled = super::super::pool::alloc_view(8192, 8);
    let pool = super::super::view::backing_of(pooled as usize);
    assert_eq!(
        transfer_view(boxed(pooled), TransferAs::Uint8Array),
        Err(TransferRefusal::Untransferable)
    );
    assert!(!is_detached_buffer(pool));

    let owner = bytes::from_slice(bytes::Brand::Uint8Array, &[1, 2]);
    let alias = ensure_buffer_ab_alias(cell(owner));
    crate::clone_markers::mark_untransferable(crate::value::js_nanbox_pointer(alias as i64));
    assert_eq!(
        transfer_view(owner, TransferAs::Same),
        Err(TransferRefusal::Untransferable)
    );
    assert_eq!(contents(owner), [1, 2]);

    let sab = js_shared_array_buffer_new(4);
    let shared =
        super::super::store::new_view(GC_TYPE_BUFFER_UINT8ARRAY, sab as usize, 0, 4, false);
    assert_eq!(
        transfer_view(boxed(shared), TransferAs::Same),
        Err(TransferRefusal::Shared)
    );

    let empty = bytes::from_slice(bytes::Brand::Uint8Array, &[]);
    assert_eq!(
        transfer_view(empty, TransferAs::Same),
        Err(TransferRefusal::Empty)
    );
    let tail = super::super::from::zeroed_array_buffer_storage(4);

    assert_eq!(
        transfer_view(boxed(tail), TransferAs::Same),
        Err(TransferRefusal::NotAView)
    );
    assert_eq!(
        transfer_view(
            f64::from_bits(crate::value::TAG_UNDEFINED),
            TransferAs::Same
        ),
        Err(TransferRefusal::NotAView)
    );
}

/// A zero-length view over a non-empty buffer still moves the buffer (a
/// byte stream's `respondWithNewView` of an empty view after close).
#[test]
fn a_zero_length_view_transfers_a_non_empty_buffer() {
    let _lock = crate::gc::global_side_table_test_lock();
    let ab = super::super::from::zeroed_array_buffer_storage(4);
    let at_end = super::super::store::new_view(GC_TYPE_BUFFER_UINT8ARRAY, ab as usize, 4, 0, false);
    let out = transfer_view(boxed(at_end), TransferAs::Same).unwrap();
    assert!(is_detached_buffer(ab as usize));
    assert_eq!(view_extent(out), Some((4, 0, 4)));
}

#[test]
fn a_resizable_source_yields_a_resizable_buffer() {
    let _lock = crate::gc::global_side_table_test_lock();
    let rab = super::super::resizable::alloc_resizable_array_buffer(4, 16);
    let view = super::super::store::new_view(GC_TYPE_BUFFER_UINT8ARRAY, rab as usize, 0, 0, true);
    let out = transfer_view(boxed(view), TransferAs::Same).unwrap();
    let owner = unsafe { super::super::store::owner(cell(out)) };
    assert_eq!(resizable_max_byte_length(owner), Some(16));
    assert!(super::super::view::is_length_tracking(cell(out)));
    assert_eq!(unsafe { super::super::store::length(cell(out)) }, 4);
}

/// A length-tracking view over an odd buffer covers whole elements only; the
/// Uint8Array over its bytes does not reach the byte after them.
#[test]
fn a_tracking_view_becomes_a_fixed_uint8array() {
    let _lock = crate::gc::global_side_table_test_lock();
    let rab = super::super::resizable::alloc_resizable_array_buffer(5, 8);
    let typed = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_INT16, 1);
    let brand = unsafe { (*super::super::store::header(typed as usize)).obj_type };
    let view = super::super::store::new_view(brand, rab as usize, 0, 0, true);
    let out = transfer_view(boxed(view), TransferAs::Uint8Array).unwrap();
    assert_eq!(view_extent(out), Some((0, 4, 5)));
    assert!(!super::super::view::is_length_tracking(cell(out)));
}

/// The source is rooted while the new buffer allocates, and the result
/// survives a collection on its own root.
#[test]
fn source_and_result_survive_collection() {
    crate::pheap::scan::test_force_scan();
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let scope = crate::gc::RuntimeHandleScope::new();
    let body: Vec<u8> = (0..5000u32).map(|i| (i * 7) as u8).collect();
    let view = scope.root_nanbox_f64(bytes::from_slice(bytes::Brand::Uint8Array, &body));
    let _policy = crate::gc::ByteStorePolicyTestGuard::new(256);
    let out =
        scope.root_nanbox_f64(transfer_view(view.get_nanbox_f64(), TransferAs::Same).unwrap());
    crate::gc::js_gc_collect();
    assert_eq!(contents(out.get_nanbox_f64()), body);
    assert!(is_detached_buffer(cell(view.get_nanbox_f64())));
}

#[test]
fn view_prefix_aliases_the_buffer_in_the_class_of_its_template() {
    let _lock = crate::gc::global_side_table_test_lock();
    let (view, ab) = offset_view();
    let typed = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_INT16, 1);
    let prefix = view_prefix(view, 2, boxed(typed.cast())).unwrap();
    assert_eq!(unsafe { super::super::store::owner(cell(prefix)) }, ab);
    assert_eq!(super::super::view::byte_offset_of(cell(prefix)), 2);
    assert_eq!(unsafe { super::super::store::length(cell(prefix)) }, 1);
    assert_eq!(
        type_of(prefix),
        unsafe { (*super::super::store::header(typed as usize)).obj_type } & !0x20
    );
    let empty = view_prefix(view, 0, view).unwrap();
    assert_eq!(unsafe { super::super::store::length(cell(empty)) }, 0);
    assert_eq!(view_prefix(view, 7, view), None);
    detach_array_buffer(ab);
    assert_eq!(view_prefix(view, 1, view), None);
}

fn data(value: f64) -> usize {
    unsafe { super::super::store::data(cell(value)) as usize }
}

/// `new Uint8Array(new ArrayBuffer(len))` whose byte `i` is `i as u8`.
fn counted(len: usize) -> f64 {
    let body: Vec<u8> = (0..len).map(|i| i as u8).collect();
    bytes::from_slice(bytes::Brand::Uint8Array, &body)
}

/// Native bytes keep their address and their accounting, and are freed once,
/// with the buffer that holds them last.
#[test]
fn native_bytes_move() {
    crate::pheap::scan::test_force_scan();
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    use std::sync::atomic::Ordering::SeqCst;
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let scope = crate::gc::RuntimeHandleScope::new();
    let before = LIVE_BACKINGS.load(SeqCst);
    let view = scope.root_nanbox_f64(counted(8192));
    let address = data(view.get_nanbox_f64());
    let accounted = || {
        (
            crate::gc::test_external_side_live_bytes(),
            super::super::header::array_buffer_backing_bytes(),
        )
    };
    let at_birth = accounted();
    let first = scope
        .root_nanbox_f64(transfer_view(view.get_nanbox_f64(), TransferAs::Uint8Array).unwrap());
    let second =
        scope.root_nanbox_f64(transfer_view(first.get_nanbox_f64(), TransferAs::Same).unwrap());
    assert_eq!(accounted(), at_birth);
    crate::gc::js_gc_collect();
    let out = second.get_nanbox_f64();
    assert_eq!(data(out), address);
    assert_eq!(contents(out)[8191], 8191usize as u8);
    for empty in [&view, &first] {
        assert!(is_detached_buffer(cell(empty.get_nanbox_f64())));
        assert!(contents(empty.get_nanbox_f64()).is_empty());
    }
    assert_eq!(LIVE_BACKINGS.load(SeqCst), before + 1);
    detach_array_buffer(cell(out));
    assert_eq!(LIVE_BACKINGS.load(SeqCst), before);
}

/// Inline bytes are part of their cell, and an addon's bytes are its own.
#[test]
fn bytes_that_belong_to_their_cell_or_an_addon_are_copied() {
    let _lock = crate::gc::global_side_table_test_lock();
    let small = counted(16);
    let address = data(small);
    let out = transfer_view(small, TransferAs::Same).unwrap();
    assert_ne!(data(out), address);
    assert_eq!(contents(out), (0..16).collect::<Vec<u8>>());
    assert!(is_detached_buffer(cell(small)));

    let mut addon = [5u8, 6, 7, 8];
    let foreign = boxed(buffer_alloc_foreign(addon.as_mut_ptr(), 4));
    let out = transfer_view(foreign, TransferAs::Same).unwrap();
    assert_ne!(data(out), addon.as_ptr() as usize);
    assert_eq!(contents(out), [5, 6, 7, 8]);
    assert!(is_detached_buffer(cell(foreign)));
    assert_eq!(addon, [5, 6, 7, 8]);
}

/// A pin promises native work a stable address: the bytes stay until it is
/// released, and the new buffer holds a copy.
#[test]
fn pinned_bytes_are_copied_and_freed_with_the_pin() {
    let Some(_isolated) = crate::test_support::isolated_process_guard() else {
        return;
    };
    use std::sync::atomic::Ordering::SeqCst;
    let _lock = crate::gc::global_side_table_test_lock();
    let before = LIVE_BACKINGS.load(SeqCst);
    let view = counted(8192);
    let pin = bytes::pin(view).unwrap();
    let out = transfer_view(view, TransferAs::Same).unwrap();
    assert!(is_detached_buffer(cell(view)));
    assert_ne!(data(out), pin.as_ptr() as usize);
    unsafe { *pin.as_mut_ptr() = 99 };
    assert_eq!(contents(out)[..3], [0u8, 1, 2]);
    assert_eq!(LIVE_BACKINGS.load(SeqCst), before + 2);
    drop(pin);
    assert_eq!(LIVE_BACKINGS.load(SeqCst), before + 1);
}

/// The reserved tail of a resizable buffer moves with its bytes, so the
/// result still grows in place.
#[test]
fn a_moved_resizable_buffer_grows_to_its_max() {
    let _lock = crate::gc::global_side_table_test_lock();
    let rab = super::super::resizable::alloc_resizable_array_buffer(8192, 65536);
    let view = super::super::store::new_view(GC_TYPE_BUFFER_UINT8ARRAY, rab as usize, 0, 0, true);
    let address = data(boxed(view));
    let out = transfer_view(boxed(view), TransferAs::Same).unwrap();
    assert_eq!(data(out), address);
    let owner = unsafe { super::super::store::owner(cell(out)) };
    assert_eq!(resizable_max_byte_length(owner), Some(65536));
    super::super::resizable::array_buffer_resize(owner, &[65536.0]);
    assert_eq!(contents(out), vec![0u8; 65536]);
}

/// The host owns a wasm memory's bytes, and native code may hold an arena's:
/// a program cannot detach either.
#[test]
fn wasm_memory_and_native_arena_bytes_are_refused() {
    let _lock = crate::gc::global_side_table_test_lock();
    let mut bytes = [0u8; 8];
    let ab = super::super::store::wasm_memory_buffer(bytes.as_mut_ptr(), 8);
    assert!(!crate::clone_markers::is_untransferable(boxed(ab)));
    assert!(is_untransferable_buffer(ab as usize));
    let view = super::super::store::new_view(GC_TYPE_BUFFER_UINT8ARRAY, ab as usize, 0, 4, false);
    assert_eq!(
        transfer_view(boxed(view), TransferAs::Same),
        Err(TransferRefusal::Untransferable)
    );
    assert!(!is_detached_buffer(ab as usize));

    let arena = crate::native_arena::js_native_arena_alloc(8192);
    let kind = crate::typedarray::KIND_UINT32;
    let view = crate::native_arena::js_native_arena_view(arena as u64, kind as i32, 0, 4);
    assert_eq!(
        transfer_view(boxed(view), TransferAs::Same),
        Err(TransferRefusal::Untransferable)
    );
    assert!(!is_detached_buffer(arena as usize));
}
