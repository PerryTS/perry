//! `RuntimeImports`: the function indices of the JS-bridge imports that the
//! emitter calls by themselves. Every other import goes through `mem_call`.

/// Function indices, taken from the import list in `compile`.
#[derive(Clone, Copy)]
pub(super) struct RuntimeImports {
    pub(super) string_new: u32,
    pub(super) try_end: u32,
    pub(super) has_exception: u32,
    /// `(func_name_id, arg_count, base_addr) -> f64`. The arguments go through
    /// memory: Firefox canonicalizes a NaN in a function parameter, which would
    /// lose the bits of a boxed value.
    pub(super) mem_call: u32,
    /// `mem_call` for the imports that return an i32 (`is_truthy`, `string_eq`).
    pub(super) mem_call_i32: u32,
}
