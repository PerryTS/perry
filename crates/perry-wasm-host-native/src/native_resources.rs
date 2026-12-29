//! PRIVATE typed browser resource operations. Genuine engine validation;
//! no JavaScript values/Store references escape their borrowing boundary.
use super::*;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LimitsV2 {
    pub initial: u64,
    pub maximum: u64,
    pub flags: u32,
    pub reserved: u32,
}
const _: () = assert!(std::mem::size_of::<LimitsV2>() == 24);
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ValueV2 {
    pub kind: u32,
    pub reserved: u32,
    pub bits: u64,
}
const _: () = assert!(std::mem::size_of::<ValueV2>() == 16);
fn kind(ty: ValType) -> Option<u8> {
    Some(match ty {
        ValType::I32 => 0,
        ValType::I64 => 1,
        ValType::F32 => 2,
        ValType::F64 => 3,
        ValType::ExternRef => 4,
        ValType::FuncRef => 5,
        _ => return None,
    })
}
fn ty(kind: u32) -> Option<ValType> {
    Some(match kind {
        0 => ValType::I32,
        1 => ValType::I64,
        2 => ValType::F32,
        3 => ValType::F64,
        4 => ValType::ExternRef,
        5 => ValType::FuncRef,
        _ => return None,
    })
}
fn err(message: impl ToString) -> WasmHostError {
    WasmHostError::Runtime(message.to_string())
}
fn complete(result: Option<Result<Extern, WasmHostError>>, error: *mut *mut c_char) -> *mut c_void {
    match result.unwrap_or_else(|| Err(err("native Store already borrowed"))) {
        // Creation operations run on the current generation's store.
        Ok(value) => extern_handle_in(value, host_runtime::current()),
        Err(reason) => {
            capture_err(error, reason);
            std::ptr::null_mut()
        }
    }
}
/// Create a memory in the current generation: an external ticket, or null with
/// the reason in `error`.
///
/// # Safety
/// `error` is null or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_memory_new_v2(
    limits: LimitsV2,
    error: *mut *mut c_char,
) -> *mut c_void {
    complete(
        with_host_runtime(|runtime| {
            if limits.reserved != 0 || limits.flags & !3 != 0 {
                return Err(err("unsupported memory flags"));
            }
            let mut builder = MemoryType::builder();
            builder.min(limits.initial);
            builder.max((limits.flags & 1 != 0).then_some(limits.maximum));
            builder.memory64(limits.flags & 2 != 0);
            let memory =
                Memory::new(&mut runtime.store, builder.build().map_err(err)?).map_err(err)?;
            Ok(memory.into())
        }),
        error,
    )
}
/// Create a table filled with `value`: an external ticket, or null with the
/// reason in `error`.
///
/// # Safety
/// If `value.kind` is 5 (funcref) and `value.bits` is not 0, the bits are a live
/// external ticket. `error` is null or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_table_new_v2(
    limits: LimitsV2,
    element: u32,
    value: ValueV2,
    error: *mut *mut c_char,
) -> *mut c_void {
    complete(
        with_host_runtime(|runtime| {
            if limits.reserved != 0 || limits.flags & !3 != 0 {
                return Err(err("unsupported table flags"));
            }
            let element = ty(element)
                .filter(|v| matches!(v, ValType::ExternRef | ValType::FuncRef))
                .ok_or_else(|| err("unsupported table element type"))?;
            let max = (limits.flags & 1 != 0).then_some(limits.maximum);
            if max.is_some_and(|max| max < limits.initial)
                || limits.flags & 2 == 0
                    && (limits.initial > u32::MAX as u64
                        || max.is_some_and(|max| max > u32::MAX as u64))
            {
                return Err(err("table limits out of bounds"));
            }
            let table_type = if limits.flags & 2 != 0 {
                TableType::new64(element, limits.initial, max)
            } else {
                TableType::new(element, limits.initial as u32, max.map(|v| v as u32))
            };
            if value.reserved != 0 || ty(value.kind) != Some(element) {
                return Err(err("table initializer type mismatch"));
            }
            let initial =
                super::native_v2::decode(value.kind as u8, value.bits, &mut runtime.store)
                    .map_err(err)?;
            let table = Table::new(&mut runtime.store, table_type, initial).map_err(err)?;
            Ok(table.into())
        }),
        error,
    )
}
/// Create a global that holds `value`: an external ticket, or null with the
/// reason in `error`.
///
/// # Safety
/// If `value.kind` is 5 (funcref) and `value.bits` is not 0, the bits are a live
/// external ticket. `error` is null or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_global_new_v2(
    value: ValueV2,
    mutable: u32,
    error: *mut *mut c_char,
) -> *mut c_void {
    complete(
        with_host_runtime(|runtime| {
            if value.reserved != 0 || mutable > 1 || ty(value.kind).is_none() {
                return Err(err("unsupported global type"));
            }
            let value = super::native_v2::decode(value.kind as u8, value.bits, &mut runtime.store)
                .map_err(err)?;
            Ok(Global::new(
                &mut runtime.store,
                value,
                if mutable != 0 {
                    Mutability::Var
                } else {
                    Mutability::Const
                },
            )
            .into())
        }),
        error,
    )
}
/// Return family2 Memory/3 Table/4 Global, exact actual type and limits.
///
/// # Safety
/// `handle` is null or a live external ticket of this thread. `family`,
/// `value_type` and `limits` are each null or writable for one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_resource_info_v2(
    handle: *mut c_void,
    family: *mut u32,
    value_type: *mut u32,
    limits: *mut LimitsV2,
) -> u32 {
    if family.is_null() || value_type.is_null() || limits.is_null() {
        return 0;
    }
    let Some(external) = extern_from_handle(handle) else {
        return 0;
    };
    host_runtime::with_generation(extern_generation(handle), |runtime| {
        let (f, t, l) = match external {
            Extern::Memory(memory) => {
                let t = memory.ty(&runtime.store);
                (
                    2,
                    0,
                    LimitsV2 {
                        initial: memory.size(&runtime.store),
                        maximum: t.maximum().unwrap_or(0),
                        flags: u32::from(t.maximum().is_some()) | if t.is_64() { 2 } else { 0 },
                        reserved: 0,
                    },
                )
            }
            Extern::Table(table) => {
                let t = table.ty(&runtime.store);
                let Some(k) = kind(t.element()) else { return 0 };
                (
                    3,
                    k as u32,
                    LimitsV2 {
                        initial: table.size(&runtime.store),
                        maximum: t.maximum().unwrap_or(0),
                        flags: u32::from(t.maximum().is_some()) | if t.is_64() { 2 } else { 0 },
                        reserved: 0,
                    },
                )
            }
            Extern::Global(global) => {
                let t = global.ty(&runtime.store);
                let Some(k) = kind(t.content()) else { return 0 };
                (
                    4,
                    k as u32,
                    LimitsV2 {
                        initial: 0,
                        maximum: 0,
                        flags: u32::from(t.mutability().is_mut()),
                        reserved: 0,
                    },
                )
            }
            _ => return 0,
        };
        *family = f;
        *value_type = t;
        *limits = l;
        1
    })
    .unwrap_or(0)
}
/// Write the value kinds of a function's parameters and results. With both
/// buffers null it writes the two lengths alone.
///
/// # Safety
/// `handle` is null or a live external ticket of this thread. `param_len` and
/// `result_len` are each null or writable for one value. `params` and `results`
/// are each null or writable for as many bytes as their capacity says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_function_signature_v2(
    handle: *mut c_void,
    params: *mut u8,
    param_capacity: usize,
    param_len: *mut usize,
    results: *mut u8,
    result_capacity: usize,
    result_len: *mut usize,
) -> u32 {
    if param_len.is_null() || result_len.is_null() {
        return 0;
    }
    let Some(Extern::Func(function)) = extern_from_handle(handle) else {
        return 0;
    };
    host_runtime::with_generation(extern_generation(handle), |runtime| {
        let signature = function.ty(&runtime.store);
        *param_len = signature.params().len();
        *result_len = signature.results().len();
        if params.is_null() && results.is_null() {
            return 1;
        }
        if param_capacity < *param_len
            || result_capacity < *result_len
            || params.is_null() && *param_len != 0
            || results.is_null() && *result_len != 0
        {
            return 0;
        }
        for (i, t) in signature.params().iter().enumerate() {
            let Some(k) = kind(*t) else { return 0 };
            *params.add(i) = k;
        }
        for (i, t) in signature.results().iter().enumerate() {
            let Some(k) = kind(*t) else { return 0 };
            *results.add(i) = k;
        }
        1
    })
    .unwrap_or(0)
}
/// op0 Global.get,1 Global.set,2 Table.get,3 Table.set,4 Table.grow,
/// 5 Memory.grow. Returned funcref tickets transfer only on successful return.
///
/// # Safety
/// `handle` is null or a live external ticket of this thread. `out` is null or
/// writable for one value, `error` null or writable for one pointer. For the
/// operations that store (1, 3, 4), if `value.kind` is 5 (funcref) and
/// `value.bits` is not 0, the bits are a live external ticket.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_resource_op_v2(
    handle: *mut c_void,
    op: u32,
    index: u64,
    value: ValueV2,
    out: *mut ValueV2,
    error: *mut *mut c_char,
) -> u32 {
    if out.is_null() {
        return 0;
    }
    let Some(external) = extern_from_handle(handle) else {
        return 0;
    };
    let result = host_runtime::with_generation(
        extern_generation(handle),
        |runtime| -> Result<(), WasmHostError> {
            let mut tickets = super::native_v2::Tickets::default();
            let result = match (external, op) {
                (Extern::Global(global), 0) => global.get(&runtime.store),
                (Extern::Global(global), 1) => {
                    if value.reserved != 0 {
                        return Err(err("invalid value"));
                    }
                    let input =
                        super::native_v2::decode(value.kind as u8, value.bits, &mut runtime.store)
                            .map_err(err)?;
                    global.set(&mut runtime.store, input).map_err(err)?;
                    Val::I32(0)
                }
                (Extern::Table(table), 2) => table
                    .get(&runtime.store, index)
                    .ok_or_else(|| err("table index out of bounds"))?,
                (Extern::Table(table), 3 | 4) => {
                    if value.reserved != 0 {
                        return Err(err("invalid value"));
                    }
                    let input =
                        super::native_v2::decode(value.kind as u8, value.bits, &mut runtime.store)
                            .map_err(err)?;
                    if op == 3 {
                        table.set(&mut runtime.store, index, input).map_err(err)?;
                        Val::I32(0)
                    } else {
                        Val::I64(table.grow(&mut runtime.store, index, input).map_err(err)? as i64)
                    }
                }
                (Extern::Memory(memory), 5) => {
                    Val::I64(memory.grow(&mut runtime.store, index).map_err(err)? as i64)
                }
                _ => return Err(err("incompatible resource operation")),
            };
            let (kind, bits) =
                super::native_v2::encode(&result, &runtime.store, &mut tickets).map_err(err)?;
            *out = ValueV2 {
                kind: kind as u32,
                reserved: 0,
                bits,
            };
            tickets.0.clear();
            Ok(())
        },
    )
    .unwrap_or_else(|| Err(err("native Store already borrowed")));
    match result {
        Ok(()) => 1,
        Err(reason) => {
            capture_err(error, reason);
            0
        }
    }
}

#[repr(C)]
pub struct MemoryLeaseV2 {
    pub lease: *mut c_void,
    pub data: *mut u8,
    pub length: u64,
    pub capacity: u64,
    pub generation: u64,
}
const _: () = assert!(std::mem::size_of::<MemoryLeaseV2>() == 40);
/// A memory lease and the store generation of its memory (kept alive by it).
struct Lease {
    /// Held for its Drop: it pins the memory's allocation.
    _lease: wasmi::NativeMemoryLease,
    generation: host_runtime::Gen,
}
/// Pin the current allocation of a memory. The caller gives `out.lease` back to
/// `perry_wasm_host_memory_lease_drop_v2`.
///
/// # Safety
/// `handle` is null or a live external ticket of this thread. `out` is null or
/// writable for one record.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_memory_lease_v2(
    handle: *mut c_void,
    out: *mut MemoryLeaseV2,
) -> u32 {
    if out.is_null() {
        return 0;
    }
    let Some(Extern::Memory(memory)) = extern_from_handle(handle) else {
        return 0;
    };
    let store_generation = extern_generation(handle);
    host_runtime::with_generation(store_generation, |runtime| {
        let generation = memory.perry_native_generation(&runtime.store);
        let Ok(lease) = memory.perry_native_lease(&mut runtime.store) else {
            return 0;
        };
        *out = MemoryLeaseV2 {
            data: lease.data_ptr(),
            length: lease.data_size() as u64,
            capacity: lease.allocation_capacity() as u64,
            generation,
            lease: Box::into_raw(Box::new(Lease {
                _lease: lease,
                generation: store_generation,
            }))
            .cast(),
        };
        store_generation.lease_created();
        1
    })
    .unwrap_or(0)
}
/// Release a lease; its `data` pointer is dead from here on.
///
/// # Safety
/// `lease` is null or the `lease` of a `MemoryLeaseV2` of this thread that was
/// not dropped yet, and nobody reads the memory through its `data` any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_memory_lease_drop_v2(lease: *mut c_void) {
    if lease.is_null() {
        return;
    }
    let lease = Box::from_raw(lease.cast::<Lease>());
    let generation = lease.generation;
    drop(lease);
    generation.lease_dropped();
}
