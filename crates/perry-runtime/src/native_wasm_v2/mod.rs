pub(crate) mod custody;
pub(crate) mod owned_resource;
pub(crate) mod owner_index;

mod async_ops;
mod bridge;
mod common;
pub(crate) mod constructor_facts;
pub(crate) mod constructors;
mod descriptors;
pub(crate) mod factories;
mod ffi;
mod memory_buffer;
mod metadata;
mod methods;
mod surface;
/// direct() in host_functions already validated exact owned Closure payload.
pub(crate) unsafe fn authenticates(closure: *const crate::closure::ClosureHeader) -> bool {
    if constructor_facts::is_intrinsic_code(closure) {
        return true;
    }
    let Some(info) = crate::closure::closure_info(closure) else {
        return false;
    };
    let count = (*closure).capture_count;
    count == 0 && methods::is_info(info)
        || count == 1 && (bridge::is_owned_function(closure) || memory_buffer::is_info(info))
        || count == 4 && async_ops::is_info(info)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_wasm_native_finish_v2() -> bool {
    if !crate::gc::host_active() {
        return false;
    }
    if !factories::installed() {
        return true;
    }

    if !custody::quiescent() || unsafe { owner_index::has_live_owners() } {
        return false;
    }
    if unsafe { ffi::perry_wasm_host_agent_finish_v2() } != 1 {
        return false;
    }
    owner_index::clear_after_finish();
    factories::mark_finished();
    true
}
