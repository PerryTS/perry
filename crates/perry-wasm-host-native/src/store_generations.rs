//! Store generations: an embedder that discards a realm (an in-process page
//! reload) starts a new generation so the discarded realm's WebAssembly
//! objects, and the engine and store holding them, are freed as soon as the
//! last of them dies, not only when nothing at all is live at one instant.

use super::*;

/// No WebAssembly call, import callback or deferred table operation is active.
fn no_active_call() -> bool {
    native_gc::quiescent() && ACTIVE_INSTANCE_TABLES.with(|s| s.borrow().is_empty())
}

/// Start a new store generation. Later modules and resources use a fresh
/// engine and store. Returns 1 when the current store was idle (no live
/// module, instance, external handle or memory lease) and was dropped right
/// away, 2 when it is still used: it is retired and dropped once its last
/// handle and lease are gone (wasmi's arenas are monotonic, so a store frees
/// its memories, tables and instances, and an engine its compiled code, only
/// when dropped). Returns 0, changing nothing, while a WebAssembly call or
/// import callback is active.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_begin_store_generation_v1() -> i32 {
    if !no_active_call() {
        return 0;
    }
    match host_runtime::begin_generation() {
        host_runtime::Begin::Replaced => 1,
        host_runtime::Begin::Retired => 2,
        host_runtime::Begin::Busy => 0,
    }
}

/// Reclaim the agent's current wasm store and engine only when nothing uses
/// them: no live module, instance, memory or table handle, no resource lease,
/// no active call. Returns 1 when the store was replaced, 0 when something is
/// still live (see `perry_wasm_host_begin_store_generation_v1`, which retires
/// a store in use instead).
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_reclaim_idle_store_v1() -> i32 {
    if !no_active_call() || !host_runtime::current().idle() {
        return 0;
    }
    match host_runtime::begin_generation() {
        host_runtime::Begin::Replaced => 1,
        host_runtime::Begin::Retired | host_runtime::Begin::Busy => 0,
    }
}

/// Live store generations (the current one included): 1 when no retired
/// generation is waiting for its last handle or lease.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_store_generations_v1() -> usize {
    host_runtime::generation_count()
}
