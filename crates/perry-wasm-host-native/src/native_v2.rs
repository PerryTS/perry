//! PRIVATE native V2 adapter. V1 WasmHostOps stays byte-for-byte unchanged.
//! Imports are observed/rooted ONCE in ordered runtime code before calling this
//! engine API. No property Get or JavaScript unwind occurs in these Rust frames.
use super::*;
use native_gc::{CallGuard, RootWord};
use wasmi::perry_native_trace::Resource;

/// Each record corresponds exactly to the Module import at the same index.
/// flags1 = authored JS function in resolved slot; flags2 = real typed external.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ImportV2 {
    pub external: *mut c_void,
    pub slot: u32,
    pub flags: u32,
}
const _: () = assert!(std::mem::size_of::<ImportV2>() == 16);
pub type InvokeV2 =
    unsafe extern "C" fn(u64, u32, *const u8, *const u64, usize, *const u8, *mut u64, usize) -> u32;
pub type VisitRoot = unsafe extern "C" fn(*mut c_void, *const RootWord, usize);

fn resource(value: Extern) -> Resource {
    match value {
        Extern::Func(v) => Resource::Func(v),
        Extern::Table(v) => Resource::Table(v),
        Extern::Global(v) => Resource::Global(v),
        Extern::Memory(v) => Resource::Memory(v),
    }
}
// Wire kind5: null=0 or a typed external Function ticket. Callback tickets
// are borrowed until InvokeV2 returns; exported-call tickets transfer on success.
// A runtime that retains a callback funcref MUST clone its ticket first.
const NATIVE_FUNCREF: u8 = 5;
#[derive(Default)]
pub(super) struct Tickets(pub(super) Vec<*mut c_void>);
impl Drop for Tickets {
    fn drop(&mut self) {
        for ticket in self.0.drain(..) {
            perry_wasm_host_extern_drop(ticket);
        }
    }
}
pub(super) fn encode(
    value: &Val,
    ctx: impl AsContext,
    tickets: &mut Tickets,
) -> Result<(u8, u64), wasmi::Error> {
    if let Some(value) = val_kind_bits(value) {
        return Ok(value);
    }
    match value {
        Val::ExternRef(Ref::Null) => Ok((WASM_VAL_KIND_EXTERNREF, JS_NULL_BITS)),
        Val::ExternRef(Ref::Val(value)) => value
            .data(ctx.as_context())
            .downcast_ref::<u64>()
            .copied()
            .map(|bits| (WASM_VAL_KIND_EXTERNREF, bits))
            .ok_or_else(|| wasmi::Error::new("unknown externref payload")),
        Val::FuncRef(Ref::Null) => Ok((NATIVE_FUNCREF, 0)),
        Val::FuncRef(Ref::Val(function)) => {
            let ticket = extern_handle(Extern::Func(*function));
            tickets.0.push(ticket);
            Ok((NATIVE_FUNCREF, ticket as u64))
        }
        _ => Err(wasmi::Error::new("unsupported native wasm value type")),
    }
}
pub(super) fn decode(kind: u8, bits: u64, mut ctx: impl AsContextMut) -> Result<Val, wasmi::Error> {
    match kind {
        WASM_VAL_KIND_I32 | WASM_VAL_KIND_I64 | WASM_VAL_KIND_F32 | WASM_VAL_KIND_F64 => {
            Ok(val_from_kind_bits(kind, bits))
        }
        WASM_VAL_KIND_EXTERNREF => {
            if bits == JS_NULL_BITS {
                return Ok(Val::ExternRef(Ref::Null));
            }
            native_gc::publish_js(bits);
            Ok(Val::ExternRef(Ref::Val(ExternRef::new(&mut ctx, bits))))
        }
        NATIVE_FUNCREF => {
            if bits == 0 {
                return Ok(Val::FuncRef(Ref::Null));
            }
            let generation = host_runtime::active().expect("decode runs inside a host operation");
            let Some(Extern::Func(function)) = extern_in(bits as *mut c_void, generation) else {
                return Err(wasmi::Error::new(
                    "native funcref is not a typed Function ticket of this store",
                ));
            };
            let words = native_gc::snapshot(ctx.as_context(), Resource::Func(function))
                .map_err(|error| wasmi::Error::new(error.to_string()))?;
            native_gc::publish(&words);
            Ok(Val::FuncRef(Ref::Val(function)))
        }
        _ => Err(wasmi::Error::new("unsupported native wasm wire kind")),
    }
}

/// context is the real managed instance-owner token, already rooted by caller.
/// invoke status1=normal,2=exact abrupt parked in traced context,0=protocol error.
///
/// # Safety
/// `module` is null or a live module handle of this thread. `imports` holds `count`
/// records, and the `external` of each record with flags 2 is null or a live
/// external ticket. `invoke` may be called with `context` as long as the instance
/// or one of its functions lives. `out_err` is null or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_instance_new_v2(
    module: *mut WasmModuleHandle,
    imports: *const ImportV2,
    count: usize,
    context: u64,
    invoke: InvokeV2,
    out_err: *mut *mut c_char,
) -> *mut WasmInstanceHandle {
    let Some(module) = module.as_ref() else {
        return std::ptr::null_mut();
    };
    if !native_gc::installed()
        || (count != 0 && imports.is_null())
        || count != module.0.module.imports().len()
    {
        capture_err(
            out_err,
            WasmHostError::Link("native wasm custody or ordered imports invalid".into()),
        );
        return std::ptr::null_mut();
    }
    let imports = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(imports, count)
    };
    let generation = module.0.generation;
    let result = host_runtime::with_generation(generation, |runtime| -> Result<WasmInstanceHandle, WasmHostError> {
        let mut externals = Vec::with_capacity(count);
        let mut roots = vec![RootWord {
            kind: 2,
            reserved: 0,
            bits: context,
        }];
        for (required, provided) in module.0.module.imports().zip(imports) {
            match provided.flags {
                1 => {
                    if !provided.external.is_null() {
                        return Err(WasmHostError::Link(
                            "callback import has external handle".into(),
                        ));
                    }
                    let ExternType::Func(ty) = required.ty() else {
                        return Err(WasmHostError::Link("non-function callback import".into()));
                    };
                    let slot = provided.slot;
                    let function = Func::new(
                        &mut runtime.store,
                        ty.clone(),
                        move |mut caller, params, results| {
                            native_gc::account_active(&caller);
                            let mut tickets = Tickets::default();
                            let mut kinds = Vec::with_capacity(params.len());
                            let mut bits = Vec::with_capacity(params.len());
                            for value in params {
                                let (kind, value) = encode(value, &caller, &mut tickets)?;
                                kinds.push(kind);
                                bits.push(value);
                            }
                            let result_kinds: Vec<_> = results
                                .iter()
                                .map(|v| match v.ty() {
                                    ValType::I32 => 0,
                                    ValType::I64 => 1,
                                    ValType::F32 => 2,
                                    ValType::F64 => 3,
                                    ValType::ExternRef => 4,
                                    ValType::FuncRef => NATIVE_FUNCREF,
                                    _ => 255,
                                })
                                .collect();
                            if result_kinds.contains(&255) {
                                return Err(wasmi::Error::new(
                                    "unsupported native callback result type",
                                ));
                            }
                            let mut output = vec![0; results.len()];
                            let _caller = host_runtime::ImportCallbackScope::enter(&mut caller);
                            let status = unsafe {
                                invoke(
                                    context,
                                    slot,
                                    kinds.as_ptr(),
                                    bits.as_ptr(),
                                    bits.len(),
                                    result_kinds.as_ptr(),
                                    output.as_mut_ptr(),
                                    output.len(),
                                )
                            };
                            match status {
                                1 => {
                                    for ((out, &kind), bits) in
                                        results.iter_mut().zip(&result_kinds).zip(output)
                                    {
                                        *out = decode(kind, bits, &mut caller)?;
                                    }
                                    Ok(())
                                }
                                2 => Err(wasmi::Error::new("native JS abrupt completion")),
                                _ => Err(wasmi::Error::new("invalid native invocation completion")),
                            }
                        },
                    );
                    assert!(function.set_perry_host_context(&mut runtime.store, context));
                    externals.push(Extern::Func(function));
                }
                2 => {
                    let external = extern_in(provided.external, generation).ok_or_else(|| {
                        WasmHostError::Link(
                            "invalid external import (not of this module's store generation)".into(),
                        )
                    })?;
                    roots.extend(native_gc::snapshot(&runtime.store, resource(external))?);
                    externals.push(external);
                }
                _ => return Err(WasmHostError::Link("invalid ordered import flags".into())),
            }
        }
        let _custody = CallGuard::enter(&roots).expect("native custody installed");
        let instance = wasmi::Instance::new_with_perry_context(
            &mut runtime.store,
            &module.0.module,
            &externals,
            context,
        )
        .map_err(|error| WasmHostError::Link(error.to_string()))?;
        native_gc::account(generation, &runtime.store);
        Ok(WasmInstanceHandle {
            inner: Box::new(InstanceInner {
                generation,
                store: generation.store_ptr(),
                instance,
                _module: module.clone(),
                exports: Vec::new(),
                export_handles: HashMap::new(),
                import_context: Arc::new(AtomicU64::new(context)),
                exit_code: Arc::new(AtomicI32::new(i32::MIN)),
            }),
        })
    })
    .unwrap_or_else(|| {
        Err(WasmHostError::Link(
            "native Store is already borrowed".into(),
        ))
    });
    match result {
        Ok(instance) => {
            generation.handle_created(1);
            Box::into_raw(Box::new(instance))
        }
        Err(error) => {
            capture_err(out_err, error);
            std::ptr::null_mut()
        }
    }
}

/// Snapshot into native scratch only. callback may NOT enter JS or collect.
/// kind1=Instance handle, kind2=typed External handle. Module has no JS edges.
///
/// # Safety
/// `handle` is null or a live handle of this thread, of the type that `kind` names.
/// `visit` accepts `ctx` and reads the words only during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_snapshot_v2(
    handle: *mut c_void,
    kind: u32,
    ctx: *mut c_void,
    visit: VisitRoot,
) -> u32 {
    let (generation, root) = match kind {
        1 => {
            let Some(instance) = (handle as *const WasmInstanceHandle).as_ref() else {
                return 0;
            };
            (
                instance.inner.generation,
                Resource::Instance(instance.inner.instance),
            )
        }
        2 => {
            let Some(external) = extern_from_handle(handle) else {
                return 0;
            };
            (extern_generation(handle), resource(external))
        }
        _ => return 0,
    };
    host_runtime::with_generation(generation, |runtime| {
        match native_gc::snapshot(&runtime.store, root) {
            Ok(words) => {
                visit(ctx, words.as_ptr(), words.len());
                1
            }
            Err(_) => 0,
        }
    })
    .unwrap_or(0)
}

/// Generic typed native call, including real externref input/output. Exact JS
/// exceptions remain parked in managed context until runtime consumes status0.
///
/// # Safety
/// `handle` is null or a live external ticket of this thread. `kinds` and `bits`
/// hold `count` elements each; an argument of kind 5 (funcref) whose bits are not
/// 0 is a live external ticket. `out_kinds` and `out_bits` are writable for
/// `out_capacity` elements, `out_count` is null or writable, and `out_err` is null
/// or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_call_v2(
    handle: *mut c_void,
    kinds: *const u8,
    bits: *const u64,
    count: usize,
    out_kinds: *mut u8,
    out_bits: *mut u64,
    out_capacity: usize,
    out_count: *mut usize,
    out_err: *mut *mut c_char,
) -> u32 {
    let buffers = CallBuffers {
        kinds,
        bits,
        count,
        out_kinds,
        out_bits,
        out_capacity,
        out_count,
    };
    call(handle, buffers, out_err, true)
}

/// `perry_wasm_host_call_v2` for a caller that already keeps the callee's
/// complete edge set alive: the runtime roots the callee's managed owner, whose
/// published edge bag is current at the Store's reference epoch at entry
/// (`perry_wasm_host_ref_epoch_v2`), and keeps every bag a refresh supersedes
/// until the outermost native call frame ends. The call frame then holds only
/// the argument references, so a call costs O(arguments), not O(Store graph).
///
/// # Safety
/// The contract of `perry_wasm_host_call_v2`, and the callee's edges stay rooted by
/// the runtime as said above until the call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_call_owned_v2(
    handle: *mut c_void,
    kinds: *const u8,
    bits: *const u64,
    count: usize,
    out_kinds: *mut u8,
    out_bits: *mut u64,
    out_capacity: usize,
    out_count: *mut usize,
    out_err: *mut *mut c_char,
) -> u32 {
    let buffers = CallBuffers {
        kinds,
        bits,
        count,
        out_kinds,
        out_bits,
        out_capacity,
        out_count,
    };
    call(handle, buffers, out_err, false)
}

/// The Store's reference-graph epoch (wasmi `perry_ref_epoch`): equal values
/// mean every resource snapshot would yield exactly the same root words. 0 when
/// the Store is unavailable (a genuine aliasing attempt); never a valid epoch.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_ref_epoch_v2() -> u64 {
    host_runtime::ref_epoch()
}

/// The caller's argument and result arrays of one typed call.
struct CallBuffers {
    kinds: *const u8,
    bits: *const u64,
    count: usize,
    out_kinds: *mut u8,
    out_bits: *mut u64,
    out_capacity: usize,
    out_count: *mut usize,
}

unsafe fn call(
    handle: *mut c_void,
    buffers: CallBuffers,
    out_err: *mut *mut c_char,
    snapshot_callee: bool,
) -> u32 {
    let CallBuffers {
        kinds,
        bits,
        count,
        out_kinds,
        out_bits,
        out_capacity,
        out_count,
    } = buffers;
    let Some(Extern::Func(function)) = extern_from_handle(handle) else {
        return 0;
    };
    if out_count.is_null()
        || (count != 0 && (kinds.is_null() || bits.is_null()))
        || (out_capacity != 0 && (out_kinds.is_null() || out_bits.is_null()))
    {
        return 0;
    }
    let kinds = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(kinds, count)
    };
    let bits = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(bits, count)
    };
    let generation = extern_generation(handle);
    let result =
        host_runtime::with_generation(generation, |runtime| -> Result<(), WasmHostError> {
            let mut roots = if snapshot_callee {
                native_gc::snapshot(&runtime.store, Resource::Func(function))?
            } else {
                Vec::new()
            };
            for (&kind, &bits) in kinds.iter().zip(bits) {
                if kind == WASM_VAL_KIND_EXTERNREF {
                    roots.push(RootWord {
                        kind: 1,
                        reserved: 0,
                        bits,
                    })
                } else if kind == NATIVE_FUNCREF && bits != 0 {
                    let Some(Extern::Func(function)) = extern_in(bits as *mut c_void, generation)
                    else {
                        return Err(WasmHostError::Runtime(
                            "invalid funcref argument ticket".into(),
                        ));
                    };
                    roots.extend(native_gc::snapshot(
                        &runtime.store,
                        Resource::Func(function),
                    )?);
                }
            }
            let _custody = CallGuard::enter(&roots)
                .ok_or_else(|| WasmHostError::Runtime("native custody absent".into()))?;
            let ty = function.ty(&runtime.store);
            if count != ty.params().len() || ty.results().len() > out_capacity {
                return Err(WasmHostError::Runtime(
                    "typed call arity/capacity mismatch".into(),
                ));
            }
            let args = kinds
                .iter()
                .zip(bits)
                .map(|(&kind, &bits)| decode(kind, bits, &mut runtime.store))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| WasmHostError::Runtime(e.to_string()))?;
            let mut output: Vec<_> = ty.results().iter().copied().map(Val::default).collect();
            let call = function.call(&mut runtime.store, &args, &mut output);
            native_gc::account(generation, &runtime.store);
            call.map_err(|e| WasmHostError::Runtime(e.to_string()))?;
            let mut tickets = Tickets::default();
            for (index, value) in output.iter().enumerate() {
                let (kind, bits) = encode(value, &runtime.store, &mut tickets)
                    .map_err(|e| WasmHostError::Runtime(e.to_string()))?;
                *out_kinds.add(index) = kind;
                *out_bits.add(index) = bits;
            }
            *out_count = output.len();
            // Every output is valid and all tickets now belong to the runtime.
            tickets.0.clear();
            Ok(())
        })
        .unwrap_or_else(|| {
            Err(WasmHostError::Runtime(
                "native Store already borrowed".into(),
            ))
        });
    match result {
        Ok(()) => 1,
        Err(error) => {
            capture_err(out_err, error);
            0
        }
    }
}

/// Optional LOW-LEVEL native execution adapter, not a browser admission claim.
/// Existing perry_abi::wasm_host::WasmHostOps (V1) remains unchanged.
#[repr(C)]
pub struct NativeOpsV2 {
    pub version: u32,
    pub size: u32,
    pub instance_new: unsafe extern "C" fn(
        *mut WasmModuleHandle,
        *const ImportV2,
        usize,
        u64,
        InvokeV2,
        *mut *mut c_char,
    ) -> *mut WasmInstanceHandle,
    pub snapshot: unsafe extern "C" fn(*mut c_void, u32, *mut c_void, VisitRoot) -> u32,
    pub call: unsafe extern "C" fn(
        *mut c_void,
        *const u8,
        *const u64,
        usize,
        *mut u8,
        *mut u64,
        usize,
        *mut usize,
        *mut *mut c_char,
    ) -> u32,
    pub install_custody: unsafe extern "C" fn(*const native_gc::NativeWasmCustodyV2) -> i32,
    pub finish_agent: extern "C" fn() -> i32,
}
const _: () = assert!(std::mem::size_of::<NativeOpsV2>() == 48);
static NATIVE_OPS: NativeOpsV2 = NativeOpsV2 {
    version: 2,
    size: 48,
    instance_new: perry_wasm_host_instance_new_v2,
    snapshot: perry_wasm_host_snapshot_v2,
    call: perry_wasm_host_call_v2,
    install_custody: native_gc::perry_wasm_host_install_custody_v2,
    finish_agent: perry_wasm_host_agent_finish_v2,
};
/// Returns immutable code only. A real runtime must install custody and managed
/// owners before using this optional table; exporting it does not admit Wasm.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_native_ops_v2() -> *const NativeOpsV2 {
    &NATIVE_OPS
}

/// Clone a valid engine external ticket. Never runs JS or allocates managed
/// memory; a native wrapper owns exactly one resulting reference and drops it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_external_clone_v2(handle: *mut c_void) -> *mut c_void {
    extern_from_handle(handle)
        .map(|item| extern_handle_in(item, extern_generation(handle)))
        .unwrap_or_default()
}
