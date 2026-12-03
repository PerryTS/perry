//! `RuntimeImports`: the JS-bridge runtime functions imported by the generated
//! WASM module.

/// Function indices of the `rt.*` WASM imports, assigned in import order.
#[derive(Clone, Copy)]
pub(super) struct RuntimeImports {
    pub(super) string_new: u32,
    pub(super) try_end: u32,
    pub(super) has_exception: u32,
    pub(super) mem_call: u32,
    pub(super) mem_call_i32: u32,
}
