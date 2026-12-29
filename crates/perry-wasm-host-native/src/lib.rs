//! Perry WebAssembly host runtime — wasmi wrapper.
//!
//! Isolated crate so the default Perry build does not pull `wasmi` as a
//! transitive dependency. Linked into the final binary only when the user
//! passes `--enable-wasm-runtime` to `perry compile/run`.
//!
//! Issue: <https://github.com/PerryTS/perry/issues/76>
//!
//! API is intentionally narrow and uses owned, opaque handles so callers
//! (`perry-runtime::webassembly`) never touch a `wasmi::*` type directly.
//! That keeps the wasmi version surface small and lets us swap engines
//! (wasmtime, etc.) behind the same shape later.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicI32, AtomicU64, Ordering},
};

use wasmi::{
    AsContext, AsContextMut, Engine, Extern, ExternRef, ExternType, Func, Global, Linker, Memory,
    MemoryType, Module, Mutability, Ref, Store, Table, TableType, Val, ValType,
};

mod host_runtime;
pub mod native_gc;
pub mod native_resources;
pub mod native_v2;
use host_runtime::with_host_runtime;

/// Numeric WebAssembly value used by the public Rust call API. JavaScript
/// import callbacks additionally marshal `externref`, while `funcref` values
/// cross the C boundary as opaque external handles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WasmVal {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

impl WasmVal {
    fn from_wasmi(v: &Val) -> Option<Self> {
        match v {
            Val::I32(x) => Some(WasmVal::I32(*x)),
            Val::I64(x) => Some(WasmVal::I64(*x)),
            Val::F32(x) => Some(WasmVal::F32(f32::from_bits(x.to_bits()))),
            Val::F64(x) => Some(WasmVal::F64(f64::from_bits(x.to_bits()))),
            _ => None,
        }
    }
}

/// Opaque compiled module. Cheap to clone.
#[derive(Clone)]
pub struct WasmModuleHandle(Rc<ModuleInner>);

struct ModuleInner {
    /// The store generation whose engine compiled the module: its instances
    /// live in that generation's store.
    generation: host_runtime::Gen,
    engine: Engine,
    module: Module,
    diagnostic_id: u64,
    byte_len: usize,
    /// The index of each export in the index space of its external kind, in
    /// export order. Two exports of one kind name the same external exactly
    /// when their indices are equal.
    export_indices: Box<[usize]>,
    /// The export names in binary order: wasmi lists exports sorted by name.
    export_names: Box<[Box<str>]>,
}

impl ModuleInner {
    /// The `index`th export in binary order.
    fn export_nth(&self, index: usize) -> Option<wasmi::ExportType<'_>> {
        let name = self.export_names.get(index)?;
        self.module
            .exports()
            .find(|export| export.name() == &**name)
    }
}

static NEXT_MODULE_ID: AtomicU64 = AtomicU64::new(1);

fn diagnostics_enabled() -> bool {
    std::env::var_os("PERRY_WASM_TRACE").is_some()
}

fn trace_module(module: &ModuleInner, event: &str) {
    if !diagnostics_enabled() {
        return;
    }
    let imports = module
        .module
        .imports()
        .map(|import| format!("{}.{}", import.module(), import.name()))
        .collect::<Vec<_>>()
        .join(",");
    let exports = module
        .module
        .exports()
        .map(|export| export.name())
        .collect::<Vec<_>>()
        .join(",");
    eprintln!(
        "[perry-wasm] module#{} {event} bytes={} imports=[{imports}] exports=[{exports}]",
        module.diagnostic_id, module.byte_len
    );
}

/// Opaque instance backed by its JavaScript agent's shared store. Wasm
/// instances still own their defined state, while imported externals retain
/// identity across an Emscripten main/side-module graph.
pub struct WasmInstanceHandle {
    inner: Box<InstanceInner>,
}

struct InstanceInner {
    /// The store generation the instance lives in; the instance handle keeps
    /// it alive. Instance handles never cross workers.
    generation: host_runtime::Gen,
    /// Pointer to that generation's store (stable while the generation lives).
    store: *mut Store<()>,
    instance: wasmi::Instance,
    /// Keep the module alive for the lifetime of the instance so `engine` /
    /// `module` references stay valid.
    _module: WasmModuleHandle,
    /// Exports resolved once and then called by index (#9611). Resolving by
    /// name on every call cost a `Map<Box<str>, Extern>` probe plus a
    /// `FuncType` clone plus two `Vec` allocations for the argument and result
    /// buffers — roughly the whole sub-microsecond floor of a Wasm call once
    /// the linear-memory copy was gone.
    exports: Vec<CachedExport>,
    /// `export name -> index into `exports``.
    export_handles: HashMap<String, usize>,
    import_context: Arc<AtomicU64>,
    exit_code: Arc<AtomicI32>,
}

impl WasmInstanceHandle {
    fn store(&self) -> &Store<()> {
        unsafe { &*self.inner.store }
    }

    fn store_mut(&mut self) -> &mut Store<()> {
        unsafe { &mut *self.inner.store }
    }
}

/// One resolved export: the `Func` handle, its signature, and the argument /
/// result buffers reused across calls so a steady-state call allocates nothing.
struct CachedExport {
    name: String,
    func: Func,
    params: Box<[ValType]>,
    results: Box<[ValType]>,
    args: Vec<Val>,
    outs: Vec<Val>,
}

#[derive(Clone, Copy)]
struct PendingTableValue {
    bits: u64,
    is_null: bool,
    external: *mut c_void,
}

enum PendingTableOp {
    Set {
        name: String,
        index: usize,
        value: PendingTableValue,
    },
    Grow {
        name: String,
        delta: usize,
        value: PendingTableValue,
    },
}

struct ActiveInstanceTables {
    instance: usize,
    lengths: HashMap<String, usize>,
    overrides: HashMap<(String, usize), PendingTableValue>,
    ops: Vec<PendingTableOp>,
}

thread_local! {
    /// JS imports may call methods on an exported table while wasmi already
    /// has the instance Store mutably borrowed. Queue those mutations until
    /// the Wasm call unwinds instead of re-entering the same Store through the
    /// C ABI (which would create aliased mutable Rust references).
    static ACTIVE_INSTANCE_TABLES: RefCell<Vec<ActiveInstanceTables>> = const { RefCell::new(Vec::new()) };
}

fn begin_instance_call(inst: &mut WasmInstanceHandle, store: &impl AsContext<Data = ()>) {
    let instance_id = inst as *mut WasmInstanceHandle as usize;
    let mut lengths = HashMap::new();
    for export in inst.inner._module.0.module.exports() {
        let ExternType::Table(_) = export.ty() else {
            continue;
        };
        let Some(table) = inst.inner.instance.get_table(store, export.name()) else {
            continue;
        };
        if let Ok(len) = usize::try_from(table.size(store)) {
            lengths.insert(export.name().to_string(), len);
        }
    }
    ACTIVE_INSTANCE_TABLES.with(|active| {
        active.borrow_mut().push(ActiveInstanceTables {
            instance: instance_id,
            lengths,
            overrides: HashMap::new(),
            ops: Vec::new(),
        });
    });
}

fn finish_instance_call(inst: &mut WasmInstanceHandle) -> Result<(), WasmHostError> {
    let instance_id = inst as *mut WasmInstanceHandle as usize;
    let active = ACTIVE_INSTANCE_TABLES.with(|active| active.borrow_mut().pop());
    let Some(active) = active else {
        return Ok(());
    };
    debug_assert_eq!(active.instance, instance_id);
    for op in active.ops {
        match op {
            PendingTableOp::Set { name, index, value } => {
                let Some(table) = instance_table(inst, &name) else {
                    return Err(WasmHostError::Runtime(format!(
                        "table export {name:?} disappeared during imported callback"
                    )));
                };
                let Some(value) = table_value(
                    inst,
                    table,
                    value.bits,
                    value.is_null as i32,
                    value.external,
                ) else {
                    return Err(WasmHostError::Runtime("invalid table value".into()));
                };
                table
                    .set(inst.store_mut(), index as u64, value)
                    .map_err(|error| WasmHostError::Runtime(error.to_string()))?;
            }
            PendingTableOp::Grow { name, delta, value } => {
                let Some(table) = instance_table(inst, &name) else {
                    return Err(WasmHostError::Runtime(format!(
                        "table export {name:?} disappeared during imported callback"
                    )));
                };
                let Some(value) = table_value(
                    inst,
                    table,
                    value.bits,
                    value.is_null as i32,
                    value.external,
                ) else {
                    return Err(WasmHostError::Runtime("invalid table value".into()));
                };
                table
                    .grow(inst.store_mut(), delta as u64, value)
                    .map_err(|error| WasmHostError::Runtime(error.to_string()))?;
            }
        }
    }
    Ok(())
}

fn with_active_instance_tables<R>(
    instance: usize,
    f: impl FnOnce(&mut ActiveInstanceTables) -> R,
) -> Option<R> {
    ACTIVE_INSTANCE_TABLES.with(|active| {
        let mut active = active.borrow_mut();
        let state = active
            .iter_mut()
            .rev()
            .find(|state| state.instance == instance)?;
        Some(f(state))
    })
}

pub type WasmImportCallback = unsafe extern "C" fn(
    context: u64,
    module: *const u8,
    module_len: usize,
    name: *const u8,
    name_len: usize,
    arg_kinds: *const u8,
    arg_bits: *const u64,
    arg_count: usize,
    result_kinds: *const u8,
    result_bits: *mut u64,
    result_count: usize,
) -> i32;

/// Resolve a JavaScript import value to a host-owned WebAssembly external.
/// Returning null asks the host to use the ordinary JS function callback;
/// non-function imports must resolve to a matching external.
pub type WasmImportResolverCallback = unsafe extern "C" fn(
    context: u64,
    module: *const u8,
    module_len: usize,
    name: *const u8,
    name_len: usize,
    kind: u8,
) -> *mut c_void;

/// Opaque external handle shared with the JS wrapper layer. The external is
/// copyable, and its backing entity remains owned by the thread-local store.
struct WasmExternHandle {
    item: Extern,
    /// The store generation the external lives in; the handle keeps it alive.
    generation: host_runtime::Gen,
}

#[derive(Debug)]
pub enum WasmHostError {
    Compile(String),
    Link(String),
    Runtime(String),
    InvalidExport(String),
    UnsupportedSignature(String),
}

impl std::fmt::Display for WasmHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WasmHostError::Compile(m) => write!(f, "WebAssembly.CompileError: {m}"),
            WasmHostError::Link(m) => write!(f, "WebAssembly.LinkError: {m}"),
            WasmHostError::Runtime(m) => write!(f, "WebAssembly.RuntimeError: {m}"),
            WasmHostError::InvalidExport(m) => write!(f, "Export not found: {m}"),
            WasmHostError::UnsupportedSignature(m) => {
                write!(f, "Unsupported export signature: {m}")
            }
        }
    }
}

impl std::error::Error for WasmHostError {}

/// Cheap byte-level magic check (`\0asm\01\0\0\0`). Mirrors `WebAssembly.validate`
/// — for the MVP we delegate to wasmi's full module decode.
pub fn validate(bytes: &[u8]) -> bool {
    with_host_runtime(|runtime| Module::new(runtime.engine, bytes).is_ok()).unwrap_or(false)
}

/// The external indices and the names of the export section, in its order.
#[derive(Default)]
struct ExportOrder {
    indices: Box<[usize]>,
    names: Box<[Box<str>]>,
}

/// The export section's external indices. wasmi's `ExportType` carries only
/// the name and type, and an external's identity is its index.
fn export_order(bytes: &[u8]) -> Result<ExportOrder, WasmHostError> {
    let compile_error =
        |error: wasmparser::BinaryReaderError| WasmHostError::Compile(error.to_string());
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::ExportSection(exports) = payload.map_err(compile_error)? {
            let mut indices = Vec::new();
            let mut names = Vec::new();
            for export in exports {
                let export = export.map_err(compile_error)?;
                indices.push(export.index as usize);
                names.push(Box::<str>::from(export.name));
            }
            return Ok(ExportOrder {
                indices: indices.into(),
                names: names.into(),
            });
        }
    }
    Ok(ExportOrder::default())
}

/// Compile bytes to a module. No imports resolved at this stage.
pub fn compile(bytes: &[u8]) -> Result<WasmModuleHandle, WasmHostError> {
    with_host_runtime(|runtime| {
        let engine = runtime.engine.clone();
        let module =
            Module::new(&engine, bytes).map_err(|e| WasmHostError::Compile(e.to_string()))?;
        let exports = export_order(bytes)?;
        let inner = Rc::new(ModuleInner {
            generation: host_runtime::current(),
            engine,
            module,
            diagnostic_id: NEXT_MODULE_ID.fetch_add(1, Ordering::Relaxed),
            byte_len: bytes.len(),
            export_indices: exports.indices,
            export_names: exports.names,
        });
        trace_module(&inner, "compiled");
        Ok(WasmModuleHandle(inner))
    })
    .unwrap_or_else(|| {
        Err(WasmHostError::Compile(
            "host runtime is already in use".into(),
        ))
    })
}

/// Instantiate with the module's imported numeric functions routed through an
/// optional embedding callback. Missing callbacks keep the historical typed
/// zero-result fallback. `proc_exit` records its status so the JS WASI wrapper
/// can return it after `_start` completes.
pub fn instantiate(module: &WasmModuleHandle) -> Result<WasmInstanceHandle, WasmHostError> {
    instantiate_with_import_callbacks(module, None, None, 0)
}

#[cfg(test)]
fn instantiate_with_import_callback(
    module: &WasmModuleHandle,
    import_callback: Option<WasmImportCallback>,
    import_context: u64,
) -> Result<WasmInstanceHandle, WasmHostError> {
    instantiate_with_import_callbacks(module, import_callback, None, import_context)
}

fn instantiate_with_import_callbacks(
    module: &WasmModuleHandle,
    import_callback: Option<WasmImportCallback>,
    import_resolver: Option<WasmImportResolverCallback>,
    import_context_value: u64,
) -> Result<WasmInstanceHandle, WasmHostError> {
    trace_module(&module.0, "instantiating");
    let import_context = Arc::new(AtomicU64::new(import_context_value));
    // i32::MIN is not a valid WASI process status and acts as "not exited".
    let exit_code = Arc::new(AtomicI32::new(i32::MIN));
    let mut linker = <Linker<()>>::new(&module.0.engine);
    for import in module.0.module.imports() {
        let module_name = import.module().to_owned();
        let import_name = import.name().to_owned();
        let import_kind = extern_type_kind(import.ty());
        let resolved = import_resolver
            .map(|resolver| unsafe {
                resolver(
                    import_context_value,
                    module_name.as_ptr(),
                    module_name.len(),
                    import_name.as_ptr(),
                    import_name.len(),
                    import_kind,
                )
            })
            .unwrap_or_default();
        if !resolved.is_null() {
            let external = extern_in(resolved, module.0.generation).ok_or_else(|| {
                WasmHostError::Link(format!(
                    "WebAssembly import {module_name}.{import_name} belongs to another store generation"
                ))
            })?;
            linker
                .define(&module_name, &import_name, external)
                .map_err(|e| WasmHostError::Link(e.to_string()))?;
            continue;
        }

        let ExternType::Func(ty) = import.ty() else {
            return Err(WasmHostError::Link(format!(
                "WebAssembly import {}.{} requires a {} value",
                import.module(),
                import.name(),
                extern_kind_label(import_kind),
            )));
        };
        let callback_module = module_name.clone();
        let callback_name = import_name.clone();
        let callback_context = import_context.clone();
        let callback_exit_code = exit_code.clone();
        linker
            .func_new_with_perry_context(
                &module_name,
                &import_name,
                ty.clone(),
                import_context_value,
                move |mut caller, params, results| {
                    if matches!(
                        callback_module.as_str(),
                        "wasi_snapshot_preview1" | "wasi_unstable"
                    ) && callback_name == "proc_exit"
                        && let Some(Val::I32(code)) = params.first()
                    {
                        callback_exit_code.store(*code, Ordering::Relaxed);
                    }
                    if let Some(callback) = import_callback {
                        let mut arg_kinds = Vec::with_capacity(params.len());
                        let mut arg_bits = Vec::with_capacity(params.len());
                        let mut numeric = true;
                        for param in params {
                            if let Some((kind, bits)) = val_kind_bits(param) {
                                arg_kinds.push(kind);
                                arg_bits.push(bits);
                                continue;
                            }
                            match param {
                                Val::ExternRef(Ref::Null) => {
                                    arg_kinds.push(WASM_VAL_KIND_EXTERNREF);
                                    arg_bits.push(JS_NULL_BITS);
                                }
                                Val::ExternRef(Ref::Val(value)) => {
                                    let Some(bits) = value.data(&caller).downcast_ref::<u64>()
                                    else {
                                        numeric = false;
                                        break;
                                    };
                                    arg_kinds.push(WASM_VAL_KIND_EXTERNREF);
                                    arg_bits.push(*bits);
                                }
                                _ => {
                                    numeric = false;
                                    break;
                                }
                            }
                        }
                        let mut result_kinds = Vec::with_capacity(results.len());
                        let mut result_bits = vec![0u64; results.len()];
                        for result in results.iter() {
                            if let Some((kind, _)) = val_kind_bits(result) {
                                result_kinds.push(kind);
                                continue;
                            }
                            match result {
                                Val::ExternRef(_) => result_kinds.push(WASM_VAL_KIND_EXTERNREF),
                                _ => {
                                    numeric = false;
                                    break;
                                }
                            }
                        }
                        if numeric {
                            // JavaScript may re-enter WebAssembly from here;
                            // nested host access borrows through `caller`.
                            let scope = host_runtime::ImportCallbackScope::enter(&mut caller);
                            native_gc::account_active(&caller);
                            let called = unsafe {
                                callback(
                                    callback_context.load(Ordering::Relaxed),
                                    callback_module.as_ptr(),
                                    callback_module.len(),
                                    callback_name.as_ptr(),
                                    callback_name.len(),
                                    arg_kinds.as_ptr(),
                                    arg_bits.as_ptr(),
                                    arg_bits.len(),
                                    result_kinds.as_ptr(),
                                    result_bits.as_mut_ptr(),
                                    result_bits.len(),
                                )
                            };
                            drop(scope);
                            if called != 0 {
                                for ((result, kind), bits) in results
                                    .iter_mut()
                                    .zip(result_kinds.iter())
                                    .zip(result_bits.iter())
                                {
                                    *result = if *kind == WASM_VAL_KIND_EXTERNREF {
                                        if *bits == JS_NULL_BITS {
                                            Val::ExternRef(Ref::Null)
                                        } else {
                                            native_gc::publish_js(*bits);
                                            Val::from(ExternRef::new(&mut caller, *bits))
                                        }
                                    } else {
                                        val_from_kind_bits(*kind, *bits)
                                    };
                                }
                                return Ok(());
                            }
                        }
                    }
                    if native_gc::installed() {
                        return Err(wasmi::Error::new(
                            "native WebAssembly import abrupt completion",
                        ));
                    }
                    for result in results {
                        *result = Val::default(result.ty());
                    }
                    Ok(())
                },
            )
            .map_err(|e| WasmHostError::Link(e.to_string()))?;
    }
    let generation = module.0.generation;
    let (store, instance) = host_runtime::with_generation(generation, |runtime| {
        let store = &mut runtime.store;
        let instance = linker
            .instantiate_and_start(&mut *store, &module.0.module)
            .map_err(|e| WasmHostError::Link(e.to_string()))?;
        Ok((generation.store_ptr(), instance))
    })
    .unwrap_or_else(|| Err(WasmHostError::Link("host runtime is already in use".into())))?;
    trace_module(&module.0, "instantiated");
    Ok(WasmInstanceHandle {
        inner: Box::new(InstanceInner {
            generation,
            store,
            instance,
            _module: module.clone(),
            exports: Vec::new(),
            export_handles: HashMap::new(),
            import_context,
            exit_code,
        }),
    })
}

fn coerce_numeric_value(value: WasmVal, expected: ValType) -> Option<Val> {
    match (value, expected) {
        (WasmVal::I32(value), ValType::I32) => return Some(Val::I32(value)),
        (WasmVal::I64(value), ValType::I64) => return Some(Val::I64(value)),
        _ => {}
    }
    let number = match value {
        WasmVal::I32(value) => value as f64,
        WasmVal::I64(value) => value as f64,
        WasmVal::F32(value) => value as f64,
        WasmVal::F64(value) => value,
    };
    match expected {
        ValType::I32 => Some(Val::I32(number as i32)),
        ValType::I64 => Some(Val::I64(number as i64)),
        ValType::F32 => Some(Val::F32(wasmi::F32::from_bits((number as f32).to_bits()))),
        ValType::F64 => Some(Val::F64(wasmi::F64::from_bits(number.to_bits()))),
        ValType::V128 | ValType::FuncRef | ValType::ExternRef => None,
    }
}

/// Resolve an export function to a cache index, resolving by name at most
/// once per instance. `None` when the instance has no function export by that
/// name.
fn resolve_export(inst: &mut WasmInstanceHandle, name: &str) -> Option<usize> {
    host_runtime::with_generation(inst.inner.generation, |runtime| {
        debug_assert_eq!(inst.inner.store, inst.inner.generation.store_ptr());
        if let Some(&index) = inst.inner.export_handles.get(name) {
            return Some(index);
        }
        let func = inst.inner.instance.get_func(&runtime.store, name)?;
        let ty = func.ty(&runtime.store);
        let index = inst.inner.exports.len();
        inst.inner.exports.push(CachedExport {
            name: name.to_string(),
            func,
            params: ty.params().to_vec().into_boxed_slice(),
            results: ty.results().to_vec().into_boxed_slice(),
            args: Vec::new(),
            outs: Vec::new(),
        });
        inst.inner.export_handles.insert(name.to_string(), index);
        Some(index)
    })
    .flatten()
}

/// Call a previously resolved export. Results are left in the cached entry's
/// `outs` buffer, which stays valid until the next call on the same export.
fn call_resolved_export(
    inst: &mut WasmInstanceHandle,
    index: usize,
    args: &[WasmVal],
) -> Result<(), WasmHostError> {
    {
        let entry = inst
            .inner
            .exports
            .get_mut(index)
            .ok_or_else(|| WasmHostError::InvalidExport(format!("export handle {index}")))?;
        if entry.params.len() != args.len() {
            return Err(WasmHostError::Runtime(format!(
                "{}: arity mismatch (export expects {}, got {})",
                entry.name,
                entry.params.len(),
                args.len()
            )));
        }
        entry.args.clear();
        for (value, expected) in args.iter().copied().zip(entry.params.iter().copied()) {
            let coerced = coerce_numeric_value(value, expected).ok_or_else(|| {
                WasmHostError::UnsupportedSignature(format!(
                    "{}: unsupported parameter type {expected:?}",
                    entry.name
                ))
            })?;
            entry.args.push(coerced);
        }
        entry.outs.clear();
        entry
            .outs
            .extend(entry.results.iter().copied().map(Val::default));
    }

    let mut native_custody = None;
    let call_result = host_runtime::with_generation(inst.inner.generation, |runtime| {
        if native_gc::installed() {
            let roots = native_gc::snapshot(
                &runtime.store,
                wasmi::perry_native_trace::Resource::Instance(inst.inner.instance),
            )
            .map_err(|error| wasmi::Error::new(error.to_string()))?;
            native_custody = native_gc::CallGuard::enter(&roots);
        }
        begin_instance_call(inst, &runtime.store);
        // Split the borrow: the call needs the store mutably while reading the
        // cached argument buffer and filling the cached result buffer, and all
        // three are disjoint fields of the same `InstanceInner`.
        debug_assert_eq!(inst.inner.store, inst.inner.generation.store_ptr());
        let inner = &mut *inst.inner;
        let CachedExport {
            func, args, outs, ..
        } = &mut inner.exports[index];
        func.call(&mut runtime.store, args, outs)
    })
    .map_or_else(
        || {
            Err(WasmHostError::Runtime(
                "host runtime is already in use".into(),
            ))
        },
        |result| result.map_err(|e| WasmHostError::Runtime(e.to_string())),
    );
    let table_result = finish_instance_call(inst);
    call_result?;
    table_result?;
    Ok(())
}

/// Decode the results of the most recent [`call_resolved_export`].
fn resolved_export_results(
    inst: &WasmInstanceHandle,
    index: usize,
) -> Result<Vec<WasmVal>, WasmHostError> {
    let entry = &inst.inner.exports[index];
    entry
        .outs
        .iter()
        .map(|value| {
            WasmVal::from_wasmi(value).ok_or_else(|| {
                WasmHostError::UnsupportedSignature(format!(
                    "{}: unsupported result type {:?}",
                    entry.name,
                    value.ty()
                ))
            })
        })
        .collect()
}

/// Call an exported function by name. Numeric JavaScript inputs are coerced
/// against the declared Wasm parameter types, and all numeric results are
/// returned in declaration order. wasm-bindgen uses multi-value returns for
/// pointer/length pairs, so preserving only the first result is not enough for
/// real generated glue.
pub fn call_export(
    inst: &mut WasmInstanceHandle,
    name: &str,
    args: &[WasmVal],
) -> Result<Vec<WasmVal>, WasmHostError> {
    let index =
        resolve_export(inst, name).ok_or_else(|| WasmHostError::InvalidExport(name.to_string()))?;
    call_resolved_export(inst, index, args)?;
    resolved_export_results(inst, index)
}

// ────────────────────────────────────────────────────────────────────────
// C ABI surface — these are the `extern "C"` symbols that `perry-runtime`'s
// `js_webassembly_*` shims call into via forward declarations. Keeping them
// in this isolated crate is the whole point of the design (see issue #76):
// the default Perry build never links wasmi, so the binary stays slim.
//
// Lifecycle: the runtime owns the opaque pointers and is responsible for
// calling `perry_wasm_host_module_drop` / `..._instance_drop` when its
// wrapping JSValue is GC'd. None of these functions panic — errors flow
// back through `*mut c_char` out-params (caller frees with
// `perry_wasm_host_string_free`).
// ────────────────────────────────────────────────────────────────────────

use std::ffi::{CString, c_char, c_void};
use std::slice;

fn capture_err(out_err: *mut *mut c_char, e: WasmHostError) {
    if out_err.is_null() {
        return;
    }
    let cs =
        CString::new(e.to_string()).unwrap_or_else(|_| CString::new("wasm host error").unwrap());
    unsafe { *out_err = cs.into_raw() };
}

// WASI Preview 1 (upstream perry-wasm-host/src/wasi.rs) is a node/CLI
// facility; a browser realm has no WASI, so the native host refuses to create
// a context. The entry points exist because the shared host-ops table lists
// them.
/// Refuses: this host has no WASI. The other parameters are not read.
///
/// # Safety
/// `out_err` is null or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_wasi_new(
    _config: *const u8,
    _len: usize,
    _stdio: *const i64,
    out_err: *mut *mut c_char,
) -> *mut c_void {
    capture_err(
        out_err,
        WasmHostError::Runtime("WASI is not available in the native browser host".into()),
    );
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_wasi_drop(_context: *mut c_void) {}

/// Refuses: no WASI context exists here. The other parameters are not read.
///
/// # Safety
/// `out_err` is null or writable for one pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_wasi_call(
    _context: *mut c_void,
    _syscall: usize,
    _memory: *mut u8,
    _memory_len: usize,
    _args: *const u64,
    _argc: usize,
    out_err: *mut *mut c_char,
) -> i32 {
    capture_err(
        out_err,
        WasmHostError::Runtime("WASI is not available in the native browser host".into()),
    );
    perry_abi::wasi::IMPORT_TRAP
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_string_free(s: *mut c_char) {
    if !s.is_null() {
        unsafe {
            let _ = CString::from_raw(s);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_validate(bytes: *const u8, len: usize) -> i32 {
    if bytes.is_null() {
        return 0;
    }
    let slice = unsafe { slice::from_raw_parts(bytes, len) };
    if validate(slice) { 1 } else { 0 }
}

/// Compile bytes to an opaque module handle. Returns NULL on error and writes
/// a heap-allocated error message into `*out_err`. Caller frees the message
/// via `perry_wasm_host_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_new(
    bytes: *const u8,
    len: usize,
    out_err: *mut *mut c_char,
) -> *mut WasmModuleHandle {
    if bytes.is_null() {
        capture_err(out_err, WasmHostError::Compile("null buffer".into()));
        return std::ptr::null_mut();
    }
    let slice = unsafe { slice::from_raw_parts(bytes, len) };
    match compile(slice) {
        Ok(m) => {
            m.0.generation.handle_created(0);
            Box::into_raw(Box::new(m))
        }
        Err(e) => {
            capture_err(out_err, e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_drop(module: *mut WasmModuleHandle) {
    if !module.is_null() {
        let module = unsafe { Box::from_raw(module) };
        let generation = module.0.generation;
        drop(module);
        generation.handle_dropped(0);
    }
}

/// WebAssembly external kind tags for module metadata. Mirrors the standard
/// `WebAssembly.Module.exports/imports` descriptor `kind` strings:
/// function/table/memory/global.
pub const WASM_EXTERN_KIND_FUNCTION: u8 = 0;
pub const WASM_EXTERN_KIND_TABLE: u8 = 1;
pub const WASM_EXTERN_KIND_MEMORY: u8 = 2;
pub const WASM_EXTERN_KIND_GLOBAL: u8 = 3;

fn extern_type_kind(ty: &ExternType) -> u8 {
    match ty {
        ExternType::Func(_) => WASM_EXTERN_KIND_FUNCTION,
        ExternType::Table(_) => WASM_EXTERN_KIND_TABLE,
        ExternType::Memory(_) => WASM_EXTERN_KIND_MEMORY,
        ExternType::Global(_) => WASM_EXTERN_KIND_GLOBAL,
    }
}

fn extern_kind_label(kind: u8) -> &'static str {
    match kind {
        WASM_EXTERN_KIND_FUNCTION => "function",
        WASM_EXTERN_KIND_TABLE => "table",
        WASM_EXTERN_KIND_MEMORY => "memory",
        WASM_EXTERN_KIND_GLOBAL => "global",
        _ => "external",
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_exports_len(module: *mut WasmModuleHandle) -> usize {
    if module.is_null() {
        return 0;
    }
    let module = unsafe { &*module };
    module.0.module.exports().count()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_export_at(
    module: *mut WasmModuleHandle,
    index: usize,
    out_name: *mut *const c_char,
    out_name_len: *mut usize,
    out_kind: *mut u8,
) -> i32 {
    if module.is_null() || out_name.is_null() || out_name_len.is_null() || out_kind.is_null() {
        return 0;
    }
    let module = unsafe { &*module };
    let Some(export) = module.0.export_nth(index) else {
        return 0;
    };
    let name = export.name();
    unsafe {
        *out_name = name.as_ptr() as *const c_char;
        *out_name_len = name.len();
        *out_kind = extern_type_kind(export.ty());
    }
    1
}

fn val_kind_bits(value: &Val) -> Option<(u8, u64)> {
    match value {
        Val::I32(value) => Some((WASM_VAL_KIND_I32, *value as u32 as u64)),
        Val::I64(value) => Some((WASM_VAL_KIND_I64, *value as u64)),
        Val::F32(value) => Some((WASM_VAL_KIND_F32, value.to_bits() as u64)),
        Val::F64(value) => Some((WASM_VAL_KIND_F64, value.to_bits())),
        _ => None,
    }
}

fn val_from_kind_bits(kind: u8, bits: u64) -> Val {
    match kind {
        WASM_VAL_KIND_I32 => Val::I32(bits as u32 as i32),
        WASM_VAL_KIND_I64 => Val::I64(bits as i64),
        WASM_VAL_KIND_F32 => Val::F32(wasmi::F32::from_bits(bits as u32)),
        WASM_VAL_KIND_F64 => Val::F64(wasmi::F64::from_bits(bits)),
        _ => Val::I32(0),
    }
}

/// The index of export `index` in the index space of its external kind, so an
/// embedder can give one external one identity however many names it has.
/// `usize::MAX` denotes an invalid module/index.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_export_index(
    module: *mut WasmModuleHandle,
    index: usize,
) -> usize {
    let Some(module) = (unsafe { module.as_ref() }) else {
        return usize::MAX;
    };
    module
        .0
        .export_indices
        .get(index)
        .copied()
        .unwrap_or(usize::MAX)
}

/// Return the declared parameter count for a function export. `usize::MAX`
/// denotes either a non-function export or an invalid module/index.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_export_func_arity(
    module: *mut WasmModuleHandle,
    index: usize,
) -> usize {
    let Some(module) = (unsafe { module.as_ref() }) else {
        return usize::MAX;
    };
    let Some(export) = module.0.export_nth(index) else {
        return usize::MAX;
    };
    match export.ty() {
        ExternType::Func(ty) => ty.params().len(),
        _ => usize::MAX,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_imports_len(module: *mut WasmModuleHandle) -> usize {
    if module.is_null() {
        return 0;
    }
    let module = unsafe { &*module };
    module.0.module.imports().len()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_import_at(
    module: *mut WasmModuleHandle,
    index: usize,
    out_module: *mut *const c_char,
    out_module_len: *mut usize,
    out_name: *mut *const c_char,
    out_name_len: *mut usize,
    out_kind: *mut u8,
) -> i32 {
    if module.is_null()
        || out_module.is_null()
        || out_module_len.is_null()
        || out_name.is_null()
        || out_name_len.is_null()
        || out_kind.is_null()
    {
        return 0;
    }
    let module = unsafe { &*module };
    let Some(import) = module.0.module.imports().nth(index) else {
        return 0;
    };
    let module_name = import.module();
    let name = import.name();
    unsafe {
        *out_module = module_name.as_ptr() as *const c_char;
        *out_module_len = module_name.len();
        *out_name = name.as_ptr() as *const c_char;
        *out_name_len = name.len();
        *out_kind = extern_type_kind(import.ty());
    }
    1
}

fn utf8_arg<'a>(ptr: *const c_char, len: usize) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr as *const u8, len) };
    std::str::from_utf8(bytes).ok()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_custom_sections_len(
    module: *mut WasmModuleHandle,
    name: *const c_char,
    name_len: usize,
) -> usize {
    if module.is_null() {
        return 0;
    }
    let Some(name) = utf8_arg(name, name_len) else {
        return 0;
    };
    let module = unsafe { &*module };
    module
        .0
        .module
        .custom_sections()
        .filter(|section| section.name() == name)
        .count()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_module_custom_section_at(
    module: *mut WasmModuleHandle,
    name: *const c_char,
    name_len: usize,
    nth: usize,
    out_data: *mut *const u8,
    out_data_len: *mut usize,
) -> i32 {
    if module.is_null() || out_data.is_null() || out_data_len.is_null() {
        return 0;
    }
    let Some(name) = utf8_arg(name, name_len) else {
        return 0;
    };
    let module = unsafe { &*module };
    let Some(section) = module
        .0
        .module
        .custom_sections()
        .filter(|section| section.name() == name)
        .nth(nth)
    else {
        return 0;
    };
    let data = section.data();
    unsafe {
        *out_data = data.as_ptr();
        *out_data_len = data.len();
    }
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_instance_new(
    module: *mut WasmModuleHandle,
    import_callback: Option<WasmImportCallback>,
    import_resolver: Option<WasmImportResolverCallback>,
    import_context: u64,
    out_err: *mut *mut c_char,
) -> *mut WasmInstanceHandle {
    if module.is_null() {
        capture_err(out_err, WasmHostError::Link("null module".into()));
        return std::ptr::null_mut();
    }
    let module = unsafe { &*module };
    match instantiate_with_import_callbacks(
        module,
        import_callback,
        import_resolver,
        import_context,
    ) {
        Ok(i) => {
            i.inner.generation.handle_created(1);
            Box::into_raw(Box::new(i))
        }
        Err(e) => {
            capture_err(out_err, e);
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_instance_set_import_context(
    inst: *mut WasmInstanceHandle,
    import_context: u64,
) {
    if let Some(inst) = unsafe { inst.as_mut() } {
        inst.inner
            .import_context
            .store(import_context, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_instance_import_context(inst: *mut WasmInstanceHandle) -> u64 {
    unsafe { inst.as_ref() }.map_or(0, |inst| inst.inner.import_context.load(Ordering::Relaxed))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_instance_drop(inst: *mut WasmInstanceHandle) {
    if !inst.is_null() {
        let inst = unsafe { Box::from_raw(inst) };
        let generation = inst.inner.generation;
        drop(inst);
        generation.handle_dropped(1);
    }
}

/// A handle for an external of the store the innermost host operation uses.
pub(crate) fn extern_handle(item: Extern) -> *mut c_void {
    let generation =
        host_runtime::active().expect("an external is wrapped inside a host operation");
    extern_handle_in(item, generation)
}

/// A handle for an external of `generation`'s store.
pub(crate) fn extern_handle_in(item: Extern, generation: host_runtime::Gen) -> *mut c_void {
    generation.handle_created(2);
    Box::into_raw(Box::new(WasmExternHandle { item, generation })) as *mut c_void
}

pub(crate) fn extern_from_handle(handle: *mut c_void) -> Option<Extern> {
    (!handle.is_null()).then(|| unsafe { (*(handle as *const WasmExternHandle)).item })
}

/// The store generation of a non-null external handle.
pub(crate) fn extern_generation(handle: *mut c_void) -> host_runtime::Gen {
    assert!(!handle.is_null(), "external handle");
    unsafe { (*(handle as *const WasmExternHandle)).generation }
}

/// The external of a handle, only when it lives in `generation`'s store (a
/// value used by an operation on that store).
pub(crate) fn extern_in(handle: *mut c_void, generation: host_runtime::Gen) -> Option<Extern> {
    (!handle.is_null() && extern_generation(handle) == generation)
        .then(|| unsafe { (*(handle as *const WasmExternHandle)).item })
}

/// Release an opaque external handle after its JavaScript wrapper dies.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_extern_drop(handle: *mut c_void) {
    if !handle.is_null() {
        let handle = unsafe { Box::from_raw(handle as *mut WasmExternHandle) };
        let generation = handle.generation;
        drop(handle);
        generation.handle_dropped(2);
    }
}

mod externals;

// The unit tests link no runtime to register with.
#[cfg(not(test))]
mod ops;
mod tables;
pub use tables::WASM_VAL_KIND_NONE;
use tables::*;

const JS_NULL_BITS: u64 = 0x7FFC_0000_0000_0002;

/// The arguments of a C call: parallel arrays of `count` kinds and values.
struct CallArgs {
    kinds: *const u8,
    bits: *const u64,
    count: usize,
}

/// Where a C call writes its results: parallel arrays of `capacity` kinds and
/// values, and how many it wrote.
struct CallResults {
    kinds: *mut u8,
    bits: *mut u64,
    capacity: usize,
    count: *mut usize,
}

/// Shared marshalling for both C call paths: decode the argument arrays, run
/// the export, and encode the results into the caller's output arrays.
fn call_export_c_abi(
    inst: &mut WasmInstanceHandle,
    index: usize,
    call_args: CallArgs,
    results: CallResults,
    out_err: *mut *mut c_char,
) -> i32 {
    let arg_count = call_args.count;
    let kinds = unsafe { slice::from_raw_parts(call_args.kinds, arg_count) };
    let bits = unsafe { slice::from_raw_parts(call_args.bits, arg_count) };
    let CallResults {
        kinds: out_kinds,
        bits: out_bits,
        capacity: out_capacity,
        count: out_count,
    } = results;
    let mut args: Vec<WasmVal> = Vec::with_capacity(arg_count);
    for i in 0..arg_count {
        let v = match kinds[i] {
            WASM_VAL_KIND_I32 => WasmVal::I32(bits[i] as i32),
            WASM_VAL_KIND_I64 => WasmVal::I64(bits[i] as i64),
            WASM_VAL_KIND_F32 => WasmVal::F32(f32::from_bits(bits[i] as u32)),
            WASM_VAL_KIND_F64 => WasmVal::F64(f64::from_bits(bits[i])),
            other => {
                capture_err(
                    out_err,
                    WasmHostError::UnsupportedSignature(format!("arg kind {other}")),
                );
                return 0;
            }
        };
        args.push(v);
    }
    if let Err(e) = call_resolved_export(inst, index, &args) {
        capture_err(out_err, e);
        return 0;
    }
    let values = match resolved_export_results(inst, index) {
        Ok(values) => values,
        Err(e) => {
            capture_err(out_err, e);
            return 0;
        }
    };
    if values.len() > out_capacity {
        capture_err(
            out_err,
            WasmHostError::UnsupportedSignature(format!(
                "{}: {} results exceed host capacity {out_capacity}",
                inst.inner.exports[index].name,
                values.len()
            )),
        );
        return 0;
    }
    for (offset, value) in values.iter().copied().enumerate() {
        let (kind, bits) = match value {
            WasmVal::I32(value) => (WASM_VAL_KIND_I32, value as u32 as u64),
            WasmVal::I64(value) => (WASM_VAL_KIND_I64, value as u64),
            WasmVal::F32(value) => (WASM_VAL_KIND_F32, value.to_bits() as u64),
            WasmVal::F64(value) => (WASM_VAL_KIND_F64, value.to_bits()),
        };
        unsafe {
            *out_kinds.add(offset) = kind;
            *out_bits.add(offset) = bits;
        }
    }
    unsafe { *out_count = values.len() };
    1
}

/// Call an export previously resolved by
/// [`perry_wasm_host_instance_export_handle`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_call_export_by_handle(
    inst: *mut WasmInstanceHandle,
    handle: usize,
    arg_kinds: *const u8,
    arg_bits: *const u64,
    arg_count: usize,
    out_kinds: *mut u8,
    out_bits: *mut u64,
    out_capacity: usize,
    out_count: *mut usize,
    out_err: *mut *mut c_char,
) -> i32 {
    if inst.is_null()
        || handle == 0
        || out_count.is_null()
        || (arg_count != 0 && (arg_kinds.is_null() || arg_bits.is_null()))
        || (out_capacity != 0 && (out_kinds.is_null() || out_bits.is_null()))
    {
        capture_err(out_err, WasmHostError::Runtime("null arg".into()));
        return 0;
    }
    let inst = unsafe { &mut *inst };
    call_export_c_abi(
        inst,
        handle - 1,
        CallArgs {
            kinds: arg_kinds,
            bits: arg_bits,
            count: arg_count,
        },
        CallResults {
            kinds: out_kinds,
            bits: out_bits,
            capacity: out_capacity,
            count: out_count,
        },
        out_err,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_call_export(
    inst: *mut WasmInstanceHandle,
    name: *const c_char,
    name_len: usize,
    arg_kinds: *const u8,
    arg_bits: *const u64,
    arg_count: usize,
    out_kinds: *mut u8,
    out_bits: *mut u64,
    out_capacity: usize,
    out_count: *mut usize,
    out_err: *mut *mut c_char,
) -> i32 {
    if inst.is_null()
        || name.is_null()
        || out_count.is_null()
        || (arg_count != 0 && (arg_kinds.is_null() || arg_bits.is_null()))
        || (out_capacity != 0 && (out_kinds.is_null() || out_bits.is_null()))
    {
        capture_err(out_err, WasmHostError::Runtime("null arg".into()));
        return 0;
    }
    let inst = unsafe { &mut *inst };
    let name_bytes = unsafe { slice::from_raw_parts(name as *const u8, name_len) };
    let name_str = match std::str::from_utf8(name_bytes) {
        Ok(s) => s,
        Err(_) => {
            capture_err(
                out_err,
                WasmHostError::InvalidExport("non-utf8 export name".into()),
            );
            return 0;
        }
    };
    let Some(index) = resolve_export(inst, name_str) else {
        capture_err(out_err, WasmHostError::InvalidExport(name_str.to_string()));
        return 0;
    };
    call_export_c_abi(
        inst,
        index,
        CallArgs {
            kinds: arg_kinds,
            bits: arg_bits,
            count: arg_count,
        },
        CallResults {
            kinds: out_kinds,
            bits: out_bits,
            capacity: out_capacity,
            count: out_count,
        },
        out_err,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal `(module (func (export "add") (param i32 i32) (result i32)
    ///                local.get 0 local.get 1 i32.add))`.
    const ADD_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f,
        0x01, 0x7f, 0x03, 0x02, 0x01, 0x00, 0x07, 0x07, 0x01, 0x03, 0x61, 0x64, 0x64, 0x00, 0x00,
        0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
    ];
    /// Module with an exported memory, byte load/store helpers, and a
    /// two-result function whose input is declared as f64.
    const LIVE_MEMORY_MULTI_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x0f, 0x03, 0x60, 0x00, 0x01, 0x7f,
        0x60, 0x01, 0x7f, 0x00, 0x60, 0x01, 0x7c, 0x02, 0x7f, 0x7c, 0x03, 0x04, 0x03, 0x00, 0x01,
        0x02, 0x05, 0x03, 0x01, 0x00, 0x01, 0x07, 0x20, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72,
        0x79, 0x02, 0x00, 0x04, 0x6c, 0x6f, 0x61, 0x64, 0x00, 0x00, 0x05, 0x73, 0x74, 0x6f, 0x72,
        0x65, 0x00, 0x01, 0x04, 0x70, 0x61, 0x69, 0x72, 0x00, 0x02, 0x0a, 0x1a, 0x03, 0x07, 0x00,
        0x41, 0x00, 0x2d, 0x00, 0x00, 0x0b, 0x09, 0x00, 0x41, 0x00, 0x20, 0x00, 0x3a, 0x00, 0x00,
        0x0b, 0x06, 0x00, 0x41, 0x07, 0x20, 0x00, 0x0b,
    ];
    const EXTERNREF_TABLE_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x04, 0x04, 0x01, 0x6f, 0x00, 0x02, 0x07,
        0x08, 0x01, 0x04, 0x72, 0x65, 0x66, 0x73, 0x01, 0x00,
    ];
    const EXTERNREF_TABLE_CYCLE_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x02,
        0x15, 0x01, 0x0c, 0x2e, 0x2f, 0x74, 0x61, 0x62, 0x6c, 0x65, 0x2d, 0x67, 0x6c, 0x75, 0x65,
        0x04, 0x69, 0x6e, 0x69, 0x74, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x04, 0x04, 0x01, 0x6f,
        0x00, 0x02, 0x07, 0x10, 0x02, 0x04, 0x72, 0x65, 0x66, 0x73, 0x01, 0x00, 0x05, 0x73, 0x74,
        0x61, 0x72, 0x74, 0x00, 0x01, 0x0a, 0x06, 0x01, 0x04, 0x00, 0x10, 0x00, 0x0b,
    ];
    /// `(module (import "env" "f" (func (param i32) (result i32))))`.
    const IMPORT_FUNC_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01,
        0x7f, 0x02, 0x09, 0x01, 0x03, 0x65, 0x6e, 0x76, 0x01, 0x66, 0x00, 0x00,
    ];
    /// `(module (import "env" "f" (func $f (result f64)))
    ///          (func (export "call") (result f64) call $f))`.
    pub(super) const IMPORT_F64_RESULT_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7c,
        0x02, 0x09, 0x01, 0x03, 0x65, 0x6e, 0x76, 0x01, 0x66, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00,
        0x07, 0x08, 0x01, 0x04, 0x63, 0x61, 0x6c, 0x6c, 0x00, 0x01, 0x0a, 0x06, 0x01, 0x04, 0x00,
        0x10, 0x00, 0x0b,
    ];
    /// A module with an exported memory it can GROW from inside wasm, plus
    /// byte load/store helpers at a caller-chosen offset:
    ///
    /// ```wat
    /// (module
    ///   (memory (export "memory") 1)
    ///   (func (export "load")  (param i32) (result i32) local.get 0 i32.load8_u)
    ///   (func (export "store") (param i32 i32) local.get 0 local.get 1 i32.store8)
    ///   (func (export "grow")  (param i32) (result i32) local.get 0 memory.grow))
    /// ```
    pub(super) const GROW_MEMORY_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x0b, 0x02, 0x60, 0x01, 0x7f, 0x01,
        0x7f, 0x60, 0x02, 0x7f, 0x7f, 0x00, 0x03, 0x04, 0x03, 0x00, 0x01, 0x00, 0x05, 0x03, 0x01,
        0x00, 0x01, 0x07, 0x20, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00, 0x04,
        0x6c, 0x6f, 0x61, 0x64, 0x00, 0x00, 0x05, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x00, 0x01, 0x04,
        0x67, 0x72, 0x6f, 0x77, 0x00, 0x02, 0x0a, 0x1a, 0x03, 0x07, 0x00, 0x20, 0x00, 0x2d, 0x00,
        0x00, 0x0b, 0x09, 0x00, 0x20, 0x00, 0x20, 0x01, 0x3a, 0x00, 0x00, 0x0b, 0x06, 0x00, 0x20,
        0x00, 0x40, 0x00, 0x0b,
    ];
    /// Grows the memory and THEN calls an imported function, so the import
    /// runs with the previously published span already freed:
    ///
    /// ```wat
    /// (module
    ///   (import "env" "peek" (func $peek (param i32) (result i32)))
    ///   (memory (export "memory") 1)
    ///   (func (export "store") (param i32 i32) local.get 0 local.get 1 i32.store8)
    ///   (func (export "load")  (param i32) (result i32) local.get 0 i32.load8_u)
    ///   (func (export "growThenPeek") (param i32) (result i32)
    ///     i32.const 1 memory.grow drop
    ///     local.get 0 call $peek))
    /// ```
    const GROW_THEN_IMPORT_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x0b, 0x02, 0x60, 0x01, 0x7f, 0x01,
        0x7f, 0x60, 0x02, 0x7f, 0x7f, 0x00, 0x02, 0x0c, 0x01, 0x03, 0x65, 0x6e, 0x76, 0x04, 0x70,
        0x65, 0x65, 0x6b, 0x00, 0x00, 0x03, 0x04, 0x03, 0x01, 0x00, 0x00, 0x05, 0x03, 0x01, 0x00,
        0x01, 0x07, 0x28, 0x04, 0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00, 0x05, 0x73,
        0x74, 0x6f, 0x72, 0x65, 0x00, 0x01, 0x04, 0x6c, 0x6f, 0x61, 0x64, 0x00, 0x02, 0x0c, 0x67,
        0x72, 0x6f, 0x77, 0x54, 0x68, 0x65, 0x6e, 0x50, 0x65, 0x65, 0x6b, 0x00, 0x03, 0x0a, 0x1f,
        0x03, 0x09, 0x00, 0x20, 0x00, 0x20, 0x01, 0x3a, 0x00, 0x00, 0x0b, 0x07, 0x00, 0x20, 0x00,
        0x2d, 0x00, 0x00, 0x0b, 0x0b, 0x00, 0x41, 0x01, 0x40, 0x00, 0x1a, 0x20, 0x00, 0x10, 0x00,
        0x0b,
    ];
    /// `(module (@custom "meta" "\01\02\03"))`.
    const CUSTOM_WASM: &[u8] = &[
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x00, 0x08, 0x04, 0x6d, 0x65, 0x74, 0x61,
        0x01, 0x02, 0x03,
    ];

    pub(super) fn memory_span(inst: &mut WasmInstanceHandle) -> (*mut u8, usize) {
        export_span(inst, b"memory")
    }

    /// The live span of the memory exported as `name`.
    pub(super) fn export_span(inst: *mut WasmInstanceHandle, name: &[u8]) -> (*mut u8, usize) {
        let external = externals::perry_wasm_host_instance_export_extern(
            inst,
            name.as_ptr().cast(),
            name.len(),
        );
        let mut len = 0usize;
        let ptr = externals::perry_wasm_host_memory_span(external, &mut len);
        perry_wasm_host_extern_drop(external);
        (ptr, len)
    }

    /// Emscripten minifies export names: a memory is found by its kind, under
    /// whatever names the module gives it, and its index is its identity.
    #[test]
    fn memory_exports_keep_their_names_and_their_index() {
        let bytes = wat::parse_str(
            r#"(module
                 (import "env" "m" (memory 1))
                 (func (export "f"))
                 (global (export "g") i32 (i32.const 0))
                 (export "v" (memory 0))
                 (export "w" (memory 0)))"#,
        )
        .expect("wat");
        let mut module = compile(&bytes).expect("compile");
        let index = |module: &mut WasmModuleHandle, export| {
            perry_wasm_host_module_export_index(module, export)
        };
        assert_eq!(
            [0, 1, 2, 3, 4].map(|export| index(&mut module, export)),
            [0, 0, 0, 0, usize::MAX]
        );

        let bytes = wat::parse_str(r#"(module (memory (export "v") 2))"#).expect("wat");
        let module = compile(&bytes).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        let (ptr, len) = export_span(&mut inst, b"v");
        assert!(!ptr.is_null());
        assert_eq!(len, 2 * 65536);
        let (ptr, len) = export_span(&mut inst, b"memory");
        assert!(ptr.is_null());
        assert_eq!(len, 0);
    }

    /// #9611: the span handed to the embedder IS wasmi's linear memory, not a
    /// copy of it. Both directions have to be visible with no sync call in
    /// between — that is the whole point of publishing it as `memory.buffer`.
    #[test]
    fn memory_span_aliases_the_live_linear_memory() {
        let module = compile(GROW_MEMORY_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        let (ptr, len) = memory_span(&mut inst);
        assert!(!ptr.is_null());
        assert_eq!(len, 65536);

        // Host write -> wasm read.
        unsafe { *ptr.add(3) = 7 };
        assert_eq!(
            call_export(&mut inst, "load", &[WasmVal::I32(3)]).expect("load"),
            vec![WasmVal::I32(7)]
        );

        // Wasm write -> host read.
        call_export(&mut inst, "store", &[WasmVal::I32(4), WasmVal::I32(9)]).expect("store");
        assert_eq!(unsafe { *ptr.add(4) }, 9);
    }

    /// A `memory.grow` executed inside wasm reallocates wasmi's backing store,
    /// so the previously published span can dangle. The embedder re-reads the
    /// span at every boundary where JS can observe the memory again; this pins
    /// that the re-read reports the grown size and preserves the old bytes.
    #[test]
    fn memory_span_follows_a_grow_from_inside_wasm() {
        let module = compile(GROW_MEMORY_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        call_export(&mut inst, "store", &[WasmVal::I32(5), WasmVal::I32(65)]).expect("store");
        let (_, before) = memory_span(&mut inst);
        let growths = host_runtime::memory_growths();
        call_export(&mut inst, "load", &[WasmVal::I32(5)]).expect("load");
        assert_eq!(growths, host_runtime::memory_growths());

        assert_eq!(
            call_export(&mut inst, "grow", &[WasmVal::I32(1)]).expect("grow"),
            vec![WasmVal::I32(1)],
            "memory.grow returns the previous size in pages"
        );
        assert_ne!(growths, host_runtime::memory_growths());

        let (ptr, after) = memory_span(&mut inst);
        assert_eq!(before, 65536);
        assert_eq!(after, 131072, "the re-read span reports the grown size");
        assert_eq!(
            unsafe { *ptr.add(5) },
            65,
            "bytes written before the grow survive it"
        );
        // The grown tail is addressable through the re-read span.
        unsafe { *ptr.add(70000) = 3 };
        assert_eq!(
            call_export(&mut inst, "load", &[WasmVal::I32(70000)]).expect("load"),
            vec![WasmVal::I32(3)]
        );
    }

    /// An import callback re-reads the memory span through the C ABI while
    /// wasmi still owns the store for the enclosing call. Wasm grew the memory
    /// immediately before the call, so the span the embedder published is
    /// already freed — the re-read is what keeps the JS-visible
    /// `memory.buffer` off that dangling allocation (#9611).
    unsafe extern "C" fn peek_memory_span_import_callback(
        context: u64,
        _module: *const u8,
        _module_len: usize,
        _name: *const u8,
        _name_len: usize,
        _arg_kinds: *const u8,
        arg_bits: *const u64,
        arg_count: usize,
        _result_kinds: *const u8,
        result_bits: *mut u64,
        result_count: usize,
    ) -> i32 {
        assert_eq!(arg_count, 1);
        assert_eq!(result_count, 1);
        let offset = *arg_bits as u32 as usize;
        let inst = context as *mut WasmInstanceHandle;
        let (ptr, len) = export_span(inst, b"memory");
        assert!(!ptr.is_null());
        assert_eq!(len, 131072, "the re-read span sees the grow that just ran");
        assert!(offset < len, "the grown tail is inside the re-read span");
        // Write through the re-read span exactly as a JS import handler would
        // through `memory.buffer`; the caller checks wasm can read it back.
        *ptr.add(offset) = 42;
        *result_bits = len as u32 as u64;
        1
    }

    #[test]
    fn memory_span_re_read_inside_an_import_survives_a_grow_in_the_same_call() {
        let module = compile(GROW_THEN_IMPORT_WASM).expect("compile");
        let mut inst =
            instantiate_with_import_callback(&module, Some(peek_memory_span_import_callback), 0)
                .expect("instantiate");
        let context = &mut inst as *mut WasmInstanceHandle as usize as u64;
        inst.inner.import_context.store(context, Ordering::Relaxed);
        call_export(&mut inst, "store", &[WasmVal::I32(5), WasmVal::I32(65)]).expect("store");

        assert_eq!(
            call_export(&mut inst, "growThenPeek", &[WasmVal::I32(70000)]).expect("growThenPeek"),
            vec![WasmVal::I32(131072)],
            "the import saw the grown span, not the freed one"
        );
        assert_eq!(
            call_export(&mut inst, "load", &[WasmVal::I32(70000)]).expect("load"),
            vec![WasmVal::I32(42)],
            "what the import wrote through the re-read span is in wasm memory"
        );
        assert_eq!(
            call_export(&mut inst, "load", &[WasmVal::I32(5)]).expect("load"),
            vec![WasmVal::I32(65)],
            "bytes written before the grow survive it"
        );
    }

    /// #9611: an export resolves to a handle once and every later call goes by
    /// index, skipping the by-name `get_func` probe and the `FuncType` clone.
    #[test]
    fn export_handles_resolve_once_and_call_by_index() {
        let module = compile(ADD_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        let name = b"add";
        let handle = perry_wasm_host_instance_export_handle(
            &mut inst,
            name.as_ptr() as *const c_char,
            name.len(),
        );
        assert_ne!(handle, 0);
        assert_eq!(
            perry_wasm_host_instance_export_handle(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len(),
            ),
            handle,
            "re-resolving the same export reuses its cache entry"
        );
        let missing = b"nope";
        assert_eq!(
            perry_wasm_host_instance_export_handle(
                &mut inst,
                missing.as_ptr() as *const c_char,
                missing.len(),
            ),
            0,
            "an export that does not exist has no handle"
        );

        // Repeated calls through the cached entry must not leak state between
        // calls — the argument and result buffers are reused.
        for (a, b, expected) in [(2, 3, 5), (10, 20, 30), (-1, 1, 0)] {
            let kinds = [WASM_VAL_KIND_I32, WASM_VAL_KIND_I32];
            let bits = [a as u32 as u64, b as u32 as u64];
            let mut out_kinds = [WASM_VAL_KIND_NONE; 4];
            let mut out_bits = [0u64; 4];
            let mut out_count = 0usize;
            let mut err = std::ptr::null_mut();
            assert_eq!(
                perry_wasm_host_call_export_by_handle(
                    &mut inst,
                    handle,
                    kinds.as_ptr(),
                    bits.as_ptr(),
                    2,
                    out_kinds.as_mut_ptr(),
                    out_bits.as_mut_ptr(),
                    4,
                    &mut out_count,
                    &mut err,
                ),
                1,
                "call by handle"
            );
            assert_eq!(out_count, 1);
            assert_eq!(out_kinds[0], WASM_VAL_KIND_I32);
            assert_eq!(out_bits[0] as u32 as i32, expected);
        }
    }

    /// A handle-based call carries the same arity check as the by-name path,
    /// and a zero handle is rejected rather than indexing the cache.
    #[test]
    fn call_by_handle_rejects_a_bad_arity_and_a_null_handle() {
        let module = compile(ADD_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        let name = b"add";
        let handle = perry_wasm_host_instance_export_handle(
            &mut inst,
            name.as_ptr() as *const c_char,
            name.len(),
        );
        let kinds = [WASM_VAL_KIND_I32];
        let bits = [1u64];
        let mut out_kinds = [WASM_VAL_KIND_NONE; 4];
        let mut out_bits = [0u64; 4];
        let mut out_count = 0usize;
        let mut err = std::ptr::null_mut();
        assert_eq!(
            perry_wasm_host_call_export_by_handle(
                &mut inst,
                handle,
                kinds.as_ptr(),
                bits.as_ptr(),
                1,
                out_kinds.as_mut_ptr(),
                out_bits.as_mut_ptr(),
                4,
                &mut out_count,
                &mut err,
            ),
            0,
            "one argument for a two-parameter export must fail"
        );
        assert!(!err.is_null());
        perry_wasm_host_string_free(err);

        let mut err = std::ptr::null_mut();
        assert_eq!(
            perry_wasm_host_call_export_by_handle(
                &mut inst,
                0,
                std::ptr::null(),
                std::ptr::null(),
                0,
                out_kinds.as_mut_ptr(),
                out_bits.as_mut_ptr(),
                4,
                &mut out_count,
                &mut err,
            ),
            0,
            "handle 0 means unresolved"
        );
        assert!(!err.is_null());
        perry_wasm_host_string_free(err);
    }

    #[test]
    fn validate_add_wasm() {
        assert!(validate(ADD_WASM));
        assert!(!validate(&[0x00, 0x00, 0x00, 0x00]));
    }

    #[test]
    fn instantiate_and_call_add() {
        let module = compile(ADD_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        let result =
            call_export(&mut inst, "add", &[WasmVal::I32(2), WasmVal::I32(3)]).expect("call");
        assert_eq!(result, vec![WasmVal::I32(5)]);
    }

    #[test]
    fn live_memory_round_trips_and_multi_results_are_preserved() {
        let module = compile(LIVE_MEMORY_MULTI_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");

        let (ptr, len) = memory_span(&mut inst);
        assert_eq!(len, 65536);
        unsafe { *ptr = 42 };
        assert_eq!(
            call_export(&mut inst, "load", &[]).expect("load"),
            vec![WasmVal::I32(42)]
        );

        call_export(&mut inst, "store", &[WasmVal::I32(99)]).expect("store");
        assert_eq!(unsafe { *ptr }, 99);

        assert_eq!(
            call_export(&mut inst, "pair", &[WasmVal::I32(3)]).expect("pair"),
            vec![WasmVal::I32(7), WasmVal::F64(3.0)]
        );
    }

    #[test]
    fn exported_externref_table_round_trips_host_values() {
        let module = compile(EXTERNREF_TABLE_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate");
        let name = b"refs";
        assert_eq!(
            perry_wasm_host_instance_table_len(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len()
            ),
            2
        );
        assert_eq!(
            perry_wasm_host_instance_table_set(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len(),
                1,
                0x1234,
                0,
                std::ptr::null_mut(),
            ),
            1
        );
        let mut bits = 0;
        let mut is_null = 1;
        assert_eq!(
            perry_wasm_host_instance_table_get(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len(),
                1,
                &mut bits,
                &mut is_null,
                std::ptr::null_mut(),
            ),
            1
        );
        assert_eq!((bits, is_null), (0x1234, 0));

        let mut old_len = 0;
        assert_eq!(
            perry_wasm_host_instance_table_grow(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len(),
                3,
                0,
                1,
                std::ptr::null_mut(),
                &mut old_len,
            ),
            1
        );
        assert_eq!(old_len, 2);
        assert_eq!(
            perry_wasm_host_instance_table_len(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len()
            ),
            5
        );
    }

    unsafe extern "C" fn reentrant_table_import_callback(
        context: u64,
        _module: *const u8,
        _module_len: usize,
        _name: *const u8,
        _name_len: usize,
        _arg_kinds: *const u8,
        _arg_bits: *const u64,
        _arg_count: usize,
        _result_kinds: *const u8,
        _result_bits: *mut u64,
        _result_count: usize,
    ) -> i32 {
        let inst = context as *mut WasmInstanceHandle;
        let name = b"refs";
        let mut old_len = 0;
        assert_eq!(
            perry_wasm_host_instance_table_grow(
                inst,
                name.as_ptr() as *const c_char,
                name.len(),
                2,
                0,
                1,
                std::ptr::null_mut(),
                &mut old_len,
            ),
            1
        );
        assert_eq!(old_len, 2);
        assert_eq!(
            perry_wasm_host_instance_table_set(
                inst,
                name.as_ptr() as *const c_char,
                name.len(),
                3,
                0x5678,
                0,
                std::ptr::null_mut(),
            ),
            1
        );
        1
    }

    #[test]
    fn table_mutations_from_import_callbacks_are_deferred_safely() {
        let module = compile(EXTERNREF_TABLE_CYCLE_WASM).expect("compile");
        let mut inst =
            instantiate_with_import_callback(&module, Some(reentrant_table_import_callback), 0)
                .expect("instantiate");
        let context = &mut inst as *mut WasmInstanceHandle as usize as u64;
        inst.inner.import_context.store(context, Ordering::Relaxed);
        call_export(&mut inst, "start", &[]).expect("start");

        let name = b"refs";
        assert_eq!(
            perry_wasm_host_instance_table_len(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len(),
            ),
            4
        );
        let mut bits = 0;
        let mut is_null = 1;
        assert_eq!(
            perry_wasm_host_instance_table_get(
                &mut inst,
                name.as_ptr() as *const c_char,
                name.len(),
                3,
                &mut bits,
                &mut is_null,
                std::ptr::null_mut(),
            ),
            1
        );
        assert_eq!((bits, is_null), (0x5678, 0));
    }

    #[test]
    fn wasi_proc_exit_import_records_status() {
        let bytes =
            include_bytes!("../../../tests/parity/node-suite/wasi/fixtures/exit-7-command.wasm");
        let module = compile(bytes).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate with proc_exit");
        call_export(&mut inst, "_start", &[]).expect("call _start");
        assert_eq!(inst.inner.exit_code.swap(i32::MIN, Ordering::Relaxed), 7);
    }

    #[test]
    fn placeholder_import_results_preserve_the_declared_wasm_type() {
        let module = compile(IMPORT_F64_RESULT_WASM).expect("compile");
        let mut inst = instantiate(&module).expect("instantiate with f64 import");
        let result = call_export(&mut inst, "call", &[]).expect("call import");
        assert_eq!(result, vec![WasmVal::F64(0.0)]);
    }

    unsafe extern "C" fn f64_import_callback(
        context: u64,
        module: *const u8,
        module_len: usize,
        name: *const u8,
        name_len: usize,
        _arg_kinds: *const u8,
        _arg_bits: *const u64,
        arg_count: usize,
        result_kinds: *const u8,
        result_bits: *mut u64,
        result_count: usize,
    ) -> i32 {
        assert_eq!(std::slice::from_raw_parts(module, module_len), b"env");
        assert_eq!(std::slice::from_raw_parts(name, name_len), b"f");
        assert_eq!(arg_count, 0);
        assert_eq!(result_count, 1);
        assert_eq!(*result_kinds, WASM_VAL_KIND_F64);
        *result_bits = f64::from_bits(context).to_bits();
        1
    }

    #[test]
    fn imported_functions_route_through_embedding_callback() {
        let module = compile(IMPORT_F64_RESULT_WASM).expect("compile");
        let mut inst =
            instantiate_with_import_callback(&module, Some(f64_import_callback), 6.5f64.to_bits())
                .expect("instantiate with callback");
        let result = call_export(&mut inst, "call", &[]).expect("call import");
        assert_eq!(result, vec![WasmVal::F64(6.5)]);
    }

    #[test]
    fn c_abi_reports_module_exports_imports_and_custom_sections() {
        let mut err = std::ptr::null_mut();
        let add = perry_wasm_host_module_new(ADD_WASM.as_ptr(), ADD_WASM.len(), &mut err);
        assert!(!add.is_null(), "compile add module: {err:p}");
        assert_eq!(perry_wasm_host_module_exports_len(add), 1);

        let mut name = std::ptr::null();
        let mut name_len = 0usize;
        let mut kind = u8::MAX;
        assert_eq!(
            perry_wasm_host_module_export_at(add, 0, &mut name, &mut name_len, &mut kind),
            1
        );
        let export_name =
            unsafe { std::str::from_utf8(std::slice::from_raw_parts(name as *const u8, name_len)) }
                .unwrap();
        assert_eq!(export_name, "add");
        assert_eq!(kind, WASM_EXTERN_KIND_FUNCTION);
        assert_eq!(perry_wasm_host_module_export_func_arity(add, 0), 2);
        perry_wasm_host_module_drop(add);

        let imports =
            perry_wasm_host_module_new(IMPORT_FUNC_WASM.as_ptr(), IMPORT_FUNC_WASM.len(), &mut err);
        assert!(!imports.is_null(), "compile import module: {err:p}");
        assert_eq!(perry_wasm_host_module_imports_len(imports), 1);

        let mut module_name = std::ptr::null();
        let mut module_name_len = 0usize;
        name = std::ptr::null();
        name_len = 0;
        kind = u8::MAX;
        assert_eq!(
            perry_wasm_host_module_import_at(
                imports,
                0,
                &mut module_name,
                &mut module_name_len,
                &mut name,
                &mut name_len,
                &mut kind,
            ),
            1
        );
        let import_module = unsafe {
            std::str::from_utf8(std::slice::from_raw_parts(
                module_name as *const u8,
                module_name_len,
            ))
        }
        .unwrap();
        let import_name =
            unsafe { std::str::from_utf8(std::slice::from_raw_parts(name as *const u8, name_len)) }
                .unwrap();
        assert_eq!(
            (import_module, import_name, kind),
            ("env", "f", WASM_EXTERN_KIND_FUNCTION)
        );
        perry_wasm_host_module_drop(imports);

        let custom = perry_wasm_host_module_new(CUSTOM_WASM.as_ptr(), CUSTOM_WASM.len(), &mut err);
        assert!(!custom.is_null(), "compile custom module: {err:p}");
        let section_name = b"meta";
        assert_eq!(
            perry_wasm_host_module_custom_sections_len(
                custom,
                section_name.as_ptr() as *const c_char,
                section_name.len(),
            ),
            1
        );
        let mut data = std::ptr::null();
        let mut data_len = 0usize;
        assert_eq!(
            perry_wasm_host_module_custom_section_at(
                custom,
                section_name.as_ptr() as *const c_char,
                section_name.len(),
                0,
                &mut data,
                &mut data_len,
            ),
            1
        );
        let bytes = unsafe { std::slice::from_raw_parts(data, data_len) };
        assert_eq!(bytes, &[1, 2, 3]);
        perry_wasm_host_module_drop(custom);
    }
}

#[cfg(test)]
mod reclaim_tests;
#[cfg(test)]
mod reentrancy_tests;
#[cfg(test)]
mod ref_epoch_tests;
#[cfg(test)]
mod shared_import_tests;

mod store_generations;
pub use store_generations::*;

/// Native heap Finish must collect/destroy all managed resource owners first.
/// This rejects a live handle or active callback instead of dropping its Store.
#[unsafe(no_mangle)]
pub extern "C" fn perry_wasm_host_agent_finish_v2() -> i32 {
    if !native_gc::quiescent()
        || !host_runtime::all_idle()
        || ACTIVE_INSTANCE_TABLES.with(|s| !s.borrow().is_empty())
    {
        return 0;
    }
    if !host_runtime::reset_agent() {
        return 0;
    }
    native_gc::reset_accounting();
    1
}
