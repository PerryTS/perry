//! Exact private engine C ABI. V1 operation table/layout remains unchanged.
use std::ffi::{c_char, c_void};
macro_rules! declarations { ($( $name:ident($($arg:ident:$ty:ty),*) -> $ret:ty; )*) => { unsafe extern "C" { $(pub(super) fn $name($($arg:$ty),*) -> $ret;)* } }; }
perry_abi::wasm_host_entry_points!(declarations);
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub initial: u64,
    pub maximum: u64,
    pub flags: u32,
    pub reserved: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Value {
    pub kind: u32,
    pub reserved: u32,
    pub bits: u64,
}
#[repr(C)]
pub(super) struct Import {
    pub external: *mut c_void,
    pub slot: u32,
    pub flags: u32,
}
pub(super) type Invoke =
    unsafe extern "C" fn(u64, u32, *const u8, *const u64, usize, *const u8, *mut u64, usize) -> u32;
unsafe extern "C" {
    pub(super) fn perry_wasm_host_install_custody_v2(
        table: *const super::custody::CustodyV2,
    ) -> i32;
    pub(super) fn perry_wasm_host_instance_new_v2(
        module: *mut c_void,
        imports: *const Import,
        count: usize,
        context: u64,
        invoke: Invoke,
        error: *mut *mut c_char,
    ) -> *mut c_void;

    pub(super) fn perry_wasm_host_snapshot_v2(
        handle: *mut c_void,
        kind: u32,
        context: *mut c_void,
        visit: unsafe extern "C" fn(*mut c_void, *const super::custody::RootWord, usize),
    ) -> u32;
    pub(super) fn perry_wasm_host_call_v2(
        handle: *mut c_void,
        kinds: *const u8,
        bits: *const u64,
        count: usize,
        out_kinds: *mut u8,
        out_bits: *mut u64,
        capacity: usize,
        out_count: *mut usize,
        error: *mut *mut c_char,
    ) -> u32;
    /// perry_wasm_host_call_v2 without the callee graph snapshot: the caller
    /// keeps the callee owner's current edge bag (and superseded ones) alive.
    pub(super) fn perry_wasm_host_call_owned_v2(
        handle: *mut c_void,
        kinds: *const u8,
        bits: *const u64,
        count: usize,
        out_kinds: *mut u8,
        out_bits: *mut u64,
        capacity: usize,
        out_count: *mut usize,
        error: *mut *mut c_char,
    ) -> u32;
    /// The engine Store's reference-graph epoch; 0 = unavailable.
    pub(super) fn perry_wasm_host_ref_epoch_v2() -> u64;
    pub(super) fn perry_wasm_host_function_signature_v2(
        handle: *mut c_void,
        params: *mut u8,
        param_cap: usize,
        param_len: *mut usize,
        results: *mut u8,
        result_cap: usize,
        result_len: *mut usize,
    ) -> u32;
    pub(super) fn perry_wasm_host_memory_new_v2(
        limits: Limits,
        error: *mut *mut c_char,
    ) -> *mut c_void;
    pub(super) fn perry_wasm_host_table_new_v2(
        limits: Limits,
        element: u32,
        value: Value,
        error: *mut *mut c_char,
    ) -> *mut c_void;
    pub(super) fn perry_wasm_host_global_new_v2(
        value: Value,
        mutable: u32,
        error: *mut *mut c_char,
    ) -> *mut c_void;
    pub(super) fn perry_wasm_host_resource_info_v2(
        handle: *mut c_void,
        family: *mut u32,
        value_type: *mut u32,
        limits: *mut Limits,
    ) -> u32;
    pub(super) fn perry_wasm_host_resource_op_v2(
        handle: *mut c_void,
        op: u32,
        index: u64,
        value: Value,
        out: *mut Value,
        error: *mut *mut c_char,
    ) -> u32;
    pub(super) fn perry_wasm_host_external_clone_v2(handle: *mut c_void) -> *mut c_void;
    pub(super) fn perry_wasm_host_agent_finish_v2() -> i32;
}

#[repr(C)]
pub(super) struct MemoryLease {
    pub lease: *mut c_void,
    pub data: *mut u8,
    pub length: u64,
    pub capacity: u64,
    pub generation: u64,
}
unsafe extern "C" {
    pub(super) fn perry_wasm_host_memory_lease_v2(
        handle: *mut c_void,
        out: *mut MemoryLease,
    ) -> u32;
    pub(super) fn perry_wasm_host_memory_lease_drop_v2(lease: *mut c_void);
}
