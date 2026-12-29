//! PRIVATE connected native host draft: exact resource snapshots + temporary call custody.
//! Snapshot only at a typed Store/Caller boundary before JS. cppgc reads the
//! runtime-owned managed edge bags, never this Store while Caller is active.
use super::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use wasmi::perry_native_trace::{Edge, Resource, ResourceKey};

/// kind1=tagged JSValue, kind2=exact stable managed context payload; no guesses.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RootWord {
    pub kind: u32,
    pub reserved: u32,
    pub bits: u64,
}
const _: () = assert!(std::mem::size_of::<RootWord>() == 16);

/// Code-only hooks. begin/retain/end MUST NOT allocate managed values, invoke
/// JS, collect, or alias Store. Runtime owns precise typed temporary slots.
#[repr(C)]
pub struct NativeWasmCustodyV2 {
    pub version: u32,
    pub size: u32,
    pub begin: unsafe extern "C" fn(*const RootWord, usize) -> u64,
    pub retain: unsafe extern "C" fn(u64, *const RootWord, usize),
    pub end: unsafe extern "C" fn(u64),
    pub note_bytes: unsafe extern "C" fn(usize, usize),
}
const _: () = assert!(std::mem::size_of::<NativeWasmCustodyV2>() == 40);
thread_local! {
    static BRIDGE: Cell<Option<&'static NativeWasmCustodyV2>>=const {Cell::new(None)};
    // Tokens and code only; actual JS root words live in runtime call frames.
    static ACCOUNTED_BYTES: Cell<usize> = const { Cell::new(0) };
    static PHYSICAL_OBSERVER: Cell<bool> = const { Cell::new(false) };
    static ACTIVE: RefCell<Vec<u64>>=const {RefCell::new(Vec::new())};
}

/// Install the runtime's custody table for this thread: 1 when it is the
/// installed one, 0 when it is refused.
///
/// # Safety
/// `table` is null or points to a table that is never written or freed again,
/// whose functions may be called on this thread for as long as it runs wasm.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_wasm_host_install_custody_v2(
    table: *const NativeWasmCustodyV2,
) -> i32 {
    let Some(table) = table.as_ref() else {
        return 0;
    };
    if table.version != 2 || table.size as usize != std::mem::size_of::<NativeWasmCustodyV2>() {
        return 0;
    }
    if !BRIDGE.with(|slot| match slot.get() {
        Some(old) => std::ptr::eq(old, table),
        None => true,
    }) {
        return 0;
    }
    if !super::host_runtime::install_memory_observer(&MEMORY_OBSERVER) {
        return 0;
    }
    BRIDGE.with(|slot| slot.set(Some(table)));
    PHYSICAL_OBSERVER.with(|flag| flag.set(true));
    1
}

pub(super) fn installed() -> bool {
    BRIDGE.with(|slot| slot.get().is_some())
}
pub(super) fn quiescent() -> bool {
    ACTIVE.with(|stack| stack.borrow().is_empty())
}

#[cfg(test)]
thread_local! {
    /// Test instrumentation: resources visited by `snapshot` walks.
    pub(super) static SNAPSHOT_VISITS: Cell<usize> = const { Cell::new(0) };
}

/// Exact typed graph walker. Native scratch allocations are permitted, but
/// there are NO managed allocations/callbacks between graph reads. Each root
/// word occurs once: every imported host function of an instance carries the
/// same owner context, and repeating it would only grow the managed edge bags.
pub(super) fn snapshot(
    ctx: impl AsContext,
    root: Resource,
) -> Result<Vec<RootWord>, WasmHostError> {
    let ctx = ctx.as_context();
    let mut queue = vec![root];
    let mut seen = BTreeSet::<ResourceKey>::new();
    let mut emitted = BTreeSet::<(u32, u64)>::new();
    let mut words = Vec::new();
    let mut emit = |kind: u32, bits: u64| {
        if emitted.insert((kind, bits)) {
            words.push(RootWord {
                kind,
                reserved: 0,
                bits,
            });
        }
    };
    while let Some(value) = queue.pop() {
        if !seen.insert(value.key(&ctx)) {
            continue;
        }
        #[cfg(test)]
        SNAPSHOT_VISITS.with(|visits| visits.set(visits.get() + 1));
        if let Resource::ExternRef(external) = value {
            let bits = external.data(&ctx).downcast_ref::<u64>().ok_or_else(|| {
                WasmHostError::Runtime("unrecognized native externref payload".into())
            })?;
            emit(1, *bits);
        }
        value.visit_edges(&ctx, |edge| match edge {
            Edge::Resource(value) => queue.push(value),
            Edge::HostContext(bits) => emit(2, bits),
        });
    }
    Ok(words)
}

pub(super) struct CallGuard {
    table: &'static NativeWasmCustodyV2,
    token: u64,
}
impl CallGuard {
    pub(super) fn enter(words: &[RootWord]) -> Option<Self> {
        let table = BRIDGE.with(|slot| slot.get())?;
        let token = unsafe { (table.begin)(words.as_ptr(), words.len()) };
        assert_ne!(token, 0, "native wasm root frame must be real");
        ACTIVE.with(|stack| stack.borrow_mut().push(token));
        Some(Self { table, token })
    }
}
impl Drop for CallGuard {
    fn drop(&mut self) {
        ACTIVE.with(|stack| assert_eq!(stack.borrow_mut().pop(), Some(self.token)));
        unsafe { (self.table.end)(self.token) };
    }
}
/// Publish to ALL active calls: an inner result/table mutation can subsequently
/// become an outer VM local. Retention lasts only until that outer call exits.
pub(super) fn publish(words: &[RootWord]) {
    let Some(table) = BRIDGE.with(|slot| slot.get()) else {
        return;
    };
    ACTIVE.with(|stack| {
        for &token in stack.borrow().iter() {
            unsafe { (table.retain)(token, words.as_ptr(), words.len()) }
        }
    });
}
pub(super) fn publish_js(bits: u64) {
    publish(&[RootWord {
        kind: 1,
        reserved: 0,
        bits,
    }]);
}

/// Pure native byte note. The callback MUST only book debt/counters; no GC.
/// Without the physical observer each generation's polled store size is noted.
pub(super) fn account(generation: super::host_runtime::Gen, ctx: impl AsContext) {
    if !installed() {
        return;
    }
    if PHYSICAL_OBSERVER.with(Cell::get) {
        return;
    }
    let bytes = ctx.as_context().perry_memory_bytes();
    let old = generation.accounted_replace(bytes);
    ACCOUNTED_BYTES.with(|total| total.set(total.get() + bytes - old));
    let table = BRIDGE.with(|slot| slot.get()).unwrap();
    unsafe { (table.note_bytes)(bytes.saturating_sub(old), old.saturating_sub(bytes)) };
}
/// `account` for the generation whose store the innermost operation uses.
pub(super) fn account_active(ctx: impl AsContext) {
    let generation = super::host_runtime::active().unwrap_or_else(super::host_runtime::current);
    account(generation, ctx)
}
/// A dropped generation's polled store bytes (without the physical observer)
/// are noted as freed once; the physical observer noted them as they went.
pub(super) fn release_store_bytes(bytes: usize) {
    if PHYSICAL_OBSERVER.with(Cell::get) || bytes == 0 {
        return;
    }
    ACCOUNTED_BYTES.with(|total| total.set(total.get() - bytes));
    if let Some(table) = BRIDGE.with(|slot| slot.get()) {
        unsafe { (table.note_bytes)(0, bytes) };
    }
}
pub(super) fn reset_accounting() {
    if PHYSICAL_OBSERVER.with(|flag| flag.replace(false)) {
        ACCOUNTED_BYTES.with(|bytes| {
            assert_eq!(
                bytes.get(),
                0,
                "physical engine leases outlive Store shutdown"
            )
        });
        return;
    }
    ACCOUNTED_BYTES.with(|previous| {
        let old = previous.replace(0);
        if let Some(table) = BRIDGE.with(|slot| slot.get()) {
            unsafe { (table.note_bytes)(0, old) };
        }
    });
}

/// Deferred instance table operations must acquire their typed root custody
/// BEFORE returning to JS, not only later when the pending mutation is applied.
pub(super) fn retain_pending_table_input(
    instance: &WasmInstanceHandle,
    name: &str,
    bits: u64,
    is_null: i32,
    external: *mut c_void,
) -> bool {
    if !installed() {
        return true;
    }
    super::host_runtime::with_generation(instance.inner.generation, |runtime| {
        let Some(table) = instance.inner.instance.get_table(&runtime.store, name) else {
            return false;
        };
        if is_null != 0 {
            return true;
        }
        match table.ty(&runtime.store).element() {
            ValType::ExternRef => {
                publish_js(bits);
                true
            }
            ValType::FuncRef => match extern_in(external, instance.inner.generation) {
                Some(Extern::Func(function)) => {
                    match snapshot(&runtime.store, Resource::Func(function)) {
                        Ok(words) => {
                            publish(&words);
                            true
                        }
                        Err(_) => false,
                    }
                }
                _ => false,
            },
            _ => false,
        }
    })
    .unwrap_or(false)
}

unsafe extern "C" fn note_physical(allocated: usize, freed: usize) {
    ACCOUNTED_BYTES.with(|bytes| {
        bytes.set(
            bytes
                .get()
                .checked_add(allocated)
                .and_then(|n| n.checked_sub(freed))
                .expect("engine physical memory accounting"),
        )
    });
    if let Some(table) = BRIDGE.with(|slot| slot.get()) {
        (table.note_bytes)(allocated, freed)
    }
}
static MEMORY_OBSERVER: wasmi::NativeMemoryObserver = wasmi::NativeMemoryObserver {
    note_bytes: note_physical,
};
