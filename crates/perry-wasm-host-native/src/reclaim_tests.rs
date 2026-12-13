//! perry_wasm_host_reclaim_idle_store_v1: the agent's store and engine are
//! replaced only while no handle uses them, and wasm works on the new store.

use super::externals::{
    perry_wasm_host_instance_export_extern, perry_wasm_host_memory_grow, perry_wasm_host_memory_new,
};
use super::tests::GROW_MEMORY_WASM;
use super::*;

#[test]
fn an_idle_store_is_replaced_and_a_live_handle_keeps_it() {
    let mut error: *mut c_char = std::ptr::null_mut();
    let module = perry_wasm_host_module_new(
        GROW_MEMORY_WASM.as_ptr(),
        GROW_MEMORY_WASM.len(),
        &mut error,
    );
    assert!(!module.is_null());
    assert_eq!(
        perry_wasm_host_reclaim_idle_store_v1(),
        0,
        "a live module keeps the store"
    );
    let instance = perry_wasm_host_instance_new(module, None, None, 0, &mut error);
    assert!(!instance.is_null());
    assert_eq!(
        perry_wasm_host_reclaim_idle_store_v1(),
        0,
        "a live instance keeps the store"
    );
    assert_eq!(super::tests::export_span(instance, b"memory").1, 65536);
    perry_wasm_host_instance_drop(instance);
    assert_eq!(
        perry_wasm_host_reclaim_idle_store_v1(),
        0,
        "the module still keeps the store"
    );
    perry_wasm_host_module_drop(module);
    assert_eq!(
        perry_wasm_host_reclaim_idle_store_v1(),
        1,
        "nothing uses the store: it is replaced"
    );

    // The fresh store compiles and instantiates as before.
    let module = perry_wasm_host_module_new(
        GROW_MEMORY_WASM.as_ptr(),
        GROW_MEMORY_WASM.len(),
        &mut error,
    );
    assert!(!module.is_null());
    let mut instance = perry_wasm_host_instance_new(module, None, None, 0, &mut error);
    assert!(!instance.is_null());
    let inst = unsafe { &mut *instance };
    call_export(inst, "store", &[WasmVal::I32(5), WasmVal::I32(65)]).expect("store");
    assert_eq!(
        call_export(inst, "load", &[WasmVal::I32(5)]).expect("load"),
        vec![WasmVal::I32(65)]
    );
    perry_wasm_host_instance_drop(std::mem::replace(&mut instance, std::ptr::null_mut()));
    perry_wasm_host_module_drop(module);
}

/// A store still used by a discarded realm's objects is retired, not kept as
/// the current store: new objects get a fresh store, the retired one keeps
/// serving its own objects and is dropped when its last handle goes.
#[test]
fn a_store_in_use_is_retired_and_dropped_with_its_last_handle() {
    let mut error: *mut c_char = std::ptr::null_mut();
    let old_module = perry_wasm_host_module_new(
        GROW_MEMORY_WASM.as_ptr(),
        GROW_MEMORY_WASM.len(),
        &mut error,
    );
    let old_instance = perry_wasm_host_instance_new(old_module, None, None, 0, &mut error);
    assert!(!old_instance.is_null());
    call_export(
        unsafe { &mut *old_instance },
        "store",
        &[WasmVal::I32(1), WasmVal::I32(7)],
    )
    .expect("store");
    assert_eq!(perry_wasm_host_store_generations_v1(), 1);

    assert_eq!(
        perry_wasm_host_begin_store_generation_v1(),
        2,
        "live objects: the store is retired"
    );
    assert_eq!(perry_wasm_host_store_generations_v1(), 2);
    assert_eq!(
        perry_wasm_host_reclaim_idle_store_v1(),
        1,
        "the fresh current store is idle"
    );
    assert_eq!(
        perry_wasm_host_store_generations_v1(),
        2,
        "the retired store stays while used"
    );

    // The new generation works on its own store ...
    let new_module = perry_wasm_host_module_new(
        GROW_MEMORY_WASM.as_ptr(),
        GROW_MEMORY_WASM.len(),
        &mut error,
    );
    let new_instance = perry_wasm_host_instance_new(new_module, None, None, 0, &mut error);
    assert!(!new_instance.is_null());
    call_export(
        unsafe { &mut *new_instance },
        "store",
        &[WasmVal::I32(1), WasmVal::I32(9)],
    )
    .expect("store");
    // ... and the retired one keeps serving its own instance.
    assert_eq!(
        call_export(unsafe { &mut *old_instance }, "load", &[WasmVal::I32(1)]).expect("load"),
        vec![WasmVal::I32(7)]
    );
    assert_eq!(
        call_export(unsafe { &mut *new_instance }, "load", &[WasmVal::I32(1)]).expect("load"),
        vec![WasmVal::I32(9)]
    );
    let memory = perry_wasm_host_instance_export_extern(old_instance, b"memory".as_ptr().cast(), 6);
    assert!(!memory.is_null());
    assert_eq!(
        perry_wasm_host_memory_grow(memory, 1),
        1,
        "an old external runs on its own store"
    );

    perry_wasm_host_instance_drop(old_instance);
    perry_wasm_host_module_drop(old_module);
    assert_eq!(
        perry_wasm_host_store_generations_v1(),
        2,
        "the external still uses the retired store"
    );
    perry_wasm_host_extern_drop(memory);
    assert_eq!(
        perry_wasm_host_store_generations_v1(),
        1,
        "the last handle dropped the retired store"
    );

    assert_eq!(perry_wasm_host_begin_store_generation_v1(), 2);
    perry_wasm_host_instance_drop(new_instance);
    perry_wasm_host_module_drop(new_module);
    assert_eq!(perry_wasm_host_store_generations_v1(), 1);
    assert_eq!(
        perry_wasm_host_begin_store_generation_v1(),
        1,
        "an idle store is replaced at once"
    );
}

/// A memory lease of a retired store keeps that store until it is dropped.
#[test]
fn a_memory_lease_keeps_its_retired_store() {
    let memory = perry_wasm_host_memory_new(1, 2);
    assert!(!memory.is_null());
    let mut lease = native_resources::MemoryLeaseV2 {
        lease: std::ptr::null_mut(),
        data: std::ptr::null_mut(),
        length: 0,
        capacity: 0,
        generation: 0,
    };
    assert_eq!(
        unsafe { native_resources::perry_wasm_host_memory_lease_v2(memory, &mut lease) },
        1
    );
    assert_eq!(lease.length, 65536);
    perry_wasm_host_extern_drop(memory);
    assert_eq!(
        perry_wasm_host_begin_store_generation_v1(),
        2,
        "the lease keeps the store in use"
    );
    assert_eq!(perry_wasm_host_store_generations_v1(), 2);
    unsafe { native_resources::perry_wasm_host_memory_lease_drop_v2(lease.lease) };
    assert_eq!(perry_wasm_host_store_generations_v1(), 1);
}

/// The host reference epoch covers every generation: retiring or dropping a
/// store moves it, so no edge bag is taken as current across generations.
#[test]
fn the_reference_epoch_moves_with_generation_changes() {
    let mut error: *mut c_char = std::ptr::null_mut();
    let module = perry_wasm_host_module_new(
        GROW_MEMORY_WASM.as_ptr(),
        GROW_MEMORY_WASM.len(),
        &mut error,
    );
    let first = native_v2::perry_wasm_host_ref_epoch_v2();
    assert_ne!(first, 0);
    assert_eq!(
        native_v2::perry_wasm_host_ref_epoch_v2(),
        first,
        "nothing changed"
    );
    assert_eq!(perry_wasm_host_begin_store_generation_v1(), 2);
    let retired = native_v2::perry_wasm_host_ref_epoch_v2();
    assert_ne!(retired, first, "a new generation moves the epoch");
    perry_wasm_host_module_drop(module);
    assert_eq!(perry_wasm_host_store_generations_v1(), 1);
    assert_ne!(
        native_v2::perry_wasm_host_ref_epoch_v2(),
        retired,
        "a dropped generation moves the epoch"
    );
}

/// Every realm installs the native custody (and with it the memory observer)
/// again; that stays valid while a retired generation is alive.
#[test]
fn reinstalling_the_memory_observer_with_a_retired_generation_succeeds() {
    unsafe extern "C" fn note(_allocated: usize, _freed: usize) {}
    static OBSERVER: wasmi::NativeMemoryObserver = wasmi::NativeMemoryObserver { note_bytes: note };
    assert!(host_runtime::install_memory_observer(&OBSERVER));
    let memory = perry_wasm_host_memory_new(1, 1);
    assert_eq!(perry_wasm_host_begin_store_generation_v1(), 2);
    assert!(
        host_runtime::install_memory_observer(&OBSERVER),
        "the same observer again"
    );
    perry_wasm_host_extern_drop(memory);
    assert_eq!(perry_wasm_host_store_generations_v1(), 1);
}
