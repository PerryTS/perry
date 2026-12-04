//! Buffer objects are born in the Memory object's immutable creation realm.
//! A private managed helper captures the real wrapper and is invoked through
//! the existing native provider when a borrowed getter/grow runs elsewhere.
use super::{
    bridge,
    common::*,
    ffi, owned_resource,
    surface::{self, Family},
};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
};
struct Lease(ffi::MemoryLease);
impl Drop for Lease {
    fn drop(&mut self) {
        if !self.0.lease.is_null() {
            unsafe { ffi::perry_wasm_host_memory_lease_drop_v2(self.0.lease) }
        }
    }
}
const fn info() -> &'static JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(refresh_buffer,0;with_declared(0),with_flags(crate::closure::FN_BUILTIN|crate::closure::FN_STRICT|crate::closure::FN_NON_CONSTRUCTOR))
    }
}
pub(crate) fn is_info(info: &JsFunctionInfo) -> bool {
    std::ptr::eq(info, self::info())
}
pub(super) unsafe fn initialize(memory: f64) {
    let scope = RuntimeHandleScope::new();
    let memory = scope.root_nanbox_f64(memory);
    let helper = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(info(), 1));
    helper.with_mut_ptr(|helper| {
        crate::closure::js_closure_set_capture_f64(helper, 0, memory.get_nanbox_f64())
    });
    let cell = surface::cell(memory.get_nanbox_f64(), Family::Memory);
    let owner = scope.root_nanbox_f64(owned_resource::method_owner(cell));
    let proto = prototype(owner.get_nanbox_f64(), 1).to_bits();
    helper.with_mut_ptr::<ClosureHeader, _>(|helper| {
        crate::closure::closure_set_static_prototype(helper as usize, proto)
    });
    let helper_value = helper.with_mut_ptr::<ClosureHeader, _>(|helper| boxed(helper));
    surface::set_memory_helper(memory.get_nanbox_f64(), helper_value);
    // Initial buffer birth precedes constructor/export return in the same realm.
    helper.with_const_ptr(|helper| refresh_buffer(helper, JsThis::from_f64(undefined())));
}
pub(super) unsafe fn get(memory: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let memory = scope.root_nanbox_f64(memory);
    let helper = scope.root_nanbox_f64(surface::memory_helper(memory.get_nanbox_f64()));
    invoke(helper.get_nanbox_f64(), undefined(), &[])
}
extern "C" fn refresh_buffer(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    unsafe {
        let scope = RuntimeHandleScope::new();
        let memory = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
        let cell = scope.root_raw_mut_ptr(surface::cell(memory.get_nanbox_f64(), Family::Memory));
        let mut lease = Lease(ffi::MemoryLease {
            lease: std::ptr::null_mut(),
            data: std::ptr::null_mut(),
            length: 0,
            capacity: 0,
            generation: 0,
        });
        let native = cell.with_mut_ptr(|cell| bridge::handle(cell));
        assert_eq!(
            ffi::perry_wasm_host_memory_lease_v2(native, &mut lease.0),
            1
        );
        if surface::memory_generation(memory.get_nanbox_f64()) == Some(lease.0.generation) {
            return surface::buffer(memory.get_nanbox_f64());
        }
        let previous = scope.root_nanbox_f64(surface::buffer(memory.get_nanbox_f64()));
        if previous.get_nanbox_u64() != crate::value::TAG_UNDEFINED {
            crate::buffer::wasm_memory::wasm_memory_buffer_detach(
                (previous.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
            )
        }
        let buffer = cell.with_mut_ptr(|cell| {
            crate::buffer::wasm_memory::wasm_memory_buffer(
                lease.0.data,
                lease.0.length,
                lease.0.lease,
                ffi::perry_wasm_host_memory_lease_drop_v2,
                cell,
            )
        });
        if buffer.is_null() {
            drop(lease);
            range(b"WebAssembly memory exceeds supported ArrayBuffer storage size")
        }
        lease.0.lease = std::ptr::null_mut();
        let buffer = scope.root_nanbox_f64(boxed(buffer));
        let owner =
            scope.root_nanbox_f64(cell.with_mut_ptr(|cell| owned_resource::method_owner(cell)));
        crate::object::prototype_chain::object_set_static_prototype(
            (buffer.get_nanbox_u64() & crate::value::POINTER_MASK) as usize,
            prototype(owner.get_nanbox_f64(), 14).to_bits(),
        );
        surface::set_buffer(memory.get_nanbox_f64(), buffer.get_nanbox_f64());
        surface::set_memory_generation(memory.get_nanbox_f64(), lease.0.generation);
        buffer.get_nanbox_f64()
    }
}
