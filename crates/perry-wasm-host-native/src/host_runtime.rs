//! Thread-local wasmi engine/store access, in store generations.
//!
//! All WebAssembly objects of one JavaScript agent created between two
//! generation starts share an engine and store (a *generation*). A JavaScript
//! import can legitimately re-enter WebAssembly while an outer call holds the
//! store: Emscripten's `invoke_*`/`dynCall` trampolines call a table function,
//! and imports call exports such as `_malloc`. wasmi hands the import its
//! `Caller`, which is the only live mutable view of the store for that call's
//! extent, so nested host access to the same generation is routed through the
//! innermost active `Caller` instead of borrowing the store a second time.
//!
//! wasmi's arenas are monotonic: a store frees its memories, tables and
//! instances, and an engine its compiled code, only when dropped. An embedder
//! that discards a realm (an in-process page reload) starts a new generation
//! (`begin_generation`): new objects go to a fresh engine and store, while the
//! previous generation stays alive exactly as long as one of its handles or
//! memory leases does, then is dropped. Every handle records its generation,
//! and every operation on a handle runs on that generation's store.

use std::cell::{Cell, RefCell, UnsafeCell};
use std::pin::Pin;
use wasmi::{AsContext, AsContextMut, Caller, Engine, Store, StoreContextMut};

/// The store context for one host operation: the generation's store at the
/// outermost level, or the active import callback's `Caller` when nested.
pub(super) struct HostRuntime<'a> {
    pub(super) engine: &'a Engine,
    pub(super) store: StoreContextMut<'a, ()>,
}

/// One engine and store with the handles and leases that keep it alive.
pub(super) struct Generation {
    engine: Engine,
    store: Store<()>,
    /// An outermost host operation holds this generation's store.
    root_busy: Cell<bool>,
    /// Live module / instance / external handles of this generation.
    handles: Cell<[usize; 3]>,
    /// Live memory leases of this generation's memories.
    leases: Cell<usize>,
    /// Store bytes last noted without the physical memory observer.
    pub(super) accounted: Cell<usize>,
    /// No longer the current generation: dropped once idle.
    retired: Cell<bool>,
    /// The generation's store reference epoch last seen by `ref_epoch`.
    seen_epoch: Cell<u64>,
}

/// Stable identity of a generation (its boxed address). A handle's generation
/// outlives the handle: a generation is only dropped once it has no handles.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Gen(*mut Generation);

impl Gen {
    fn get(&self) -> &Generation {
        unsafe { &*self.0 }
    }
    /// This generation's store address, recorded by instances for their
    /// direct accessors. Obtained without creating a reference to the store.
    pub(super) fn store_ptr(self) -> *mut Store<()> {
        unsafe { std::ptr::addr_of_mut!((*self.0).store) }
    }
    pub(super) fn handle_created(self, kind: usize) {
        let g = self.get();
        let mut counts = g.handles.get();
        counts[kind] = counts[kind].checked_add(1).unwrap();
        g.handles.set(counts);
    }
    pub(super) fn handle_dropped(self, kind: usize) {
        let g = self.get();
        let mut counts = g.handles.get();
        counts[kind] = counts[kind]
            .checked_sub(1)
            .expect("unbalanced Wasm handle destruction");
        g.handles.set(counts);
        if g.retired.get() {
            sweep_retired();
        }
    }
    pub(super) fn lease_created(self) {
        let g = self.get();
        g.leases.set(g.leases.get().checked_add(1).unwrap());
    }
    pub(super) fn lease_dropped(self) {
        let g = self.get();
        g.leases.set(
            g.leases
                .get()
                .checked_sub(1)
                .expect("unbalanced engine byte lease"),
        );
        if g.retired.get() {
            sweep_retired();
        }
    }
    pub(super) fn accounted_replace(self, bytes: usize) -> usize {
        self.get().accounted.replace(bytes)
    }
    pub(super) fn idle(self) -> bool {
        let g = self.get();
        g.handles.get() == [0; 3] && g.leases.get() == 0
    }
}

/// One import callback's `Caller`, lifetime-erased. It is valid exactly while
/// its `ImportCallbackScope` is alive; `busy` marks a host operation currently
/// holding a mutable view through it.
struct CallerLevel {
    caller: *mut (),
    busy: bool,
    generation: Gen,
}

/// Counts the linear-memory growths of this thread's stores. wasm grows a
/// memory without the embedder, and reallocates its bytes; the embedder
/// compares the count where JS can next observe a memory. It limits nothing.
struct GrowthCounter;

impl wasmi::ResourceLimiter for GrowthCounter {
    fn memory_growing(
        &mut self,
        _current: usize,
        _desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, wasmi_core::LimiterError> {
        MEMORY_GROWTHS.with(|count| count.set(count.get() + 1));
        Ok(true)
    }
    fn table_growing(
        &mut self,
        _current: usize,
        _desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, wasmi_core::LimiterError> {
        Ok(true)
    }
    fn instances(&self) -> usize {
        usize::MAX
    }
    fn tables(&self) -> usize {
        usize::MAX
    }
    fn memories(&self) -> usize {
        usize::MAX
    }
}

fn count_memory_growths(store: &mut Store<()>) {
    // A zero-sized value: the leak allocates nothing.
    store.limiter(|_| Box::leak(Box::new(GrowthCounter)));
}

/// How often a memory of this thread was created or asked to grow.
pub(super) fn memory_growths() -> u64 {
    MEMORY_GROWTHS.with(Cell::get)
}

thread_local! {
    static MEMORY_GROWTHS: Cell<u64> = const { Cell::new(0) };
}

fn new_generation() -> Pin<Box<UnsafeCell<Generation>>> {
    let engine = Engine::default();
    let mut store = Store::new(&engine, ());
    count_memory_growths(&mut store);
    if let Some(observer) = MEMORY_OBSERVER.with(Cell::get) {
        assert!(
            store.perry_install_memory_observer(observer),
            "a fresh store accepts its memory observer"
        );
    }
    Box::pin(UnsafeCell::new(Generation {
        engine,
        store,
        root_busy: Cell::new(false),
        handles: Cell::new([0; 3]),
        leases: Cell::new(0),
        accounted: Cell::new(0),
        retired: Cell::new(false),
        seen_epoch: Cell::new(0),
    }))
}

thread_local! {
    /// The memory observer installed into this agent's stores, installed into
    /// every later generation's store before any memory birth.
    static MEMORY_OBSERVER: Cell<Option<&'static wasmi::NativeMemoryObserver>> = const { Cell::new(None) };
    /// Every live generation; the last one is current. A `Gen` points into its box.
    static GENERATIONS: RefCell<Vec<Pin<Box<UnsafeCell<Generation>>>>> = RefCell::new(vec![new_generation()]);
    static CALLER_LEVELS: RefCell<Vec<CallerLevel>> = const { RefCell::new(Vec::new()) };
    /// Generations whose store a host operation is using, innermost last.
    static ACTIVE: RefCell<Vec<Gen>> = const { RefCell::new(Vec::new()) };
    /// Combined reference epoch over all generations (`ref_epoch`).
    static EPOCH: Cell<u64> = const { Cell::new(1) };
    static EPOCH_GENERATIONS: RefCell<Vec<Gen>> = const { RefCell::new(Vec::new()) };
}

/// The current generation: where new modules and resources are created.
pub(super) fn current() -> Gen {
    GENERATIONS.with(|generations| Gen(generations.borrow().last().unwrap().get()))
}

/// The generation whose store the innermost host operation is using.
pub(super) fn active() -> Option<Gen> {
    ACTIVE.with(|active| active.borrow().last().copied())
}

struct RootBusyGuard(Gen);

impl Drop for RootBusyGuard {
    fn drop(&mut self) {
        self.0.get().root_busy.set(false);
    }
}

struct CallerBusyGuard(usize);

impl Drop for CallerBusyGuard {
    fn drop(&mut self) {
        CALLER_LEVELS.with(|levels| {
            if let Some(level) = levels.borrow_mut().get_mut(self.0) {
                level.busy = false;
            }
        });
    }
}

struct ActiveGuard;

impl ActiveGuard {
    fn enter(generation: Gen) -> Self {
        ACTIVE.with(|active| active.borrow_mut().push(generation));
        Self
    }
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            active.borrow_mut().pop();
        });
    }
}

/// Run `f` with a mutable view of the current generation's store.
pub(super) fn with_host_runtime<R>(f: impl FnOnce(&mut HostRuntime<'_>) -> R) -> Option<R> {
    with_generation(current(), f)
}

/// Run `f` with a mutable view of `generation`'s store. Returns `None` only for
/// a genuine aliasing attempt: re-entry that is not inside an import callback
/// of the operation already holding that store.
pub(super) fn with_generation<R>(
    generation: Gen,
    f: impl FnOnce(&mut HostRuntime<'_>) -> R,
) -> Option<R> {
    let shared = generation.0;
    // Field projections only: the engine is shared, and the store is reached
    // either here (outermost) or through a Caller (nested).
    let engine = unsafe { &*std::ptr::addr_of!((*shared).engine) };
    let nested = CALLER_LEVELS.with(|levels| {
        let mut levels = levels.borrow_mut();
        let index = levels.len().checked_sub(1)?;
        let level = &mut levels[index];
        if level.generation != generation {
            // The innermost callback runs another generation's code; this
            // generation's store is reachable only at its own root.
            return None;
        }
        Some((!level.busy).then(|| {
            level.busy = true;
            (index, level.caller)
        }))
    });
    let result = match nested {
        Some(None) => None,
        Some(Some((index, caller))) => {
            let _busy = CallerBusyGuard(index);
            let _active = ActiveGuard::enter(generation);
            let caller = unsafe { &mut *(caller as *mut Caller<'_, ()>) };
            let mut runtime = HostRuntime {
                engine,
                store: caller.as_context_mut(),
            };
            let result = f(&mut runtime);
            super::native_gc::account(generation, &runtime.store);
            Some(result)
        }
        None => {
            if generation.get().root_busy.replace(true) {
                return None;
            }
            let _busy = RootBusyGuard(generation);
            let _active = ActiveGuard::enter(generation);
            let store = unsafe { &mut *std::ptr::addr_of_mut!((*shared).store) };
            let mut runtime = HostRuntime {
                engine,
                store: store.as_context_mut(),
            };
            let result = f(&mut runtime);
            super::native_gc::account(generation, &runtime.store);
            Some(result)
        }
    };
    if result.is_some() && generation.get().retired.get() {
        sweep_retired();
    }
    result
}

/// Publishes an import callback's `Caller` as the innermost store context for
/// the duration of the JavaScript callback. The trampoline must not use
/// `caller` itself while the scope is alive. The callback belongs to the
/// generation whose store the enclosing host operation is using.
pub(super) struct ImportCallbackScope;

impl ImportCallbackScope {
    pub(super) fn enter(caller: &mut Caller<'_, ()>) -> Self {
        let generation = active().expect("an import callback runs inside a host operation");
        let caller = caller as *mut Caller<'_, ()> as *mut ();
        CALLER_LEVELS.with(|levels| {
            levels.borrow_mut().push(CallerLevel {
                caller,
                busy: false,
                generation,
            })
        });
        // The callback's JavaScript runs with this generation's store held by
        // the Caller: nested accounting and handles name it.
        ACTIVE.with(|active| active.borrow_mut().push(generation));
        Self
    }
}

impl Drop for ImportCallbackScope {
    fn drop(&mut self) {
        ACTIVE.with(|active| {
            active.borrow_mut().pop();
        });
        CALLER_LEVELS.with(|levels| {
            levels.borrow_mut().pop();
        });
    }
}

/// No host operation or import callback is using any store.
fn quiet() -> bool {
    ACTIVE.with(|active| active.borrow().is_empty())
        && CALLER_LEVELS.with(|levels| levels.borrow().is_empty())
        && GENERATIONS.with(|generations| {
            generations
                .borrow()
                .iter()
                .all(|generation| !unsafe { &*generation.get() }.root_busy.get())
        })
}

/// Drop every retired generation that no handle, lease or operation uses.
/// Deferred while any store is in use; the next quiet sweep frees it.
pub(super) fn sweep_retired() {
    if !quiet() {
        return;
    }
    let dropped = GENERATIONS.with(|generations| {
        let mut generations = generations.borrow_mut();
        let mut dropped = Vec::new();
        let mut index = 0;
        while index + 1 < generations.len() {
            let generation = Gen(generations[index].get());
            if generation.get().retired.get() && generation.idle() {
                dropped.push(generations.remove(index));
            } else {
                index += 1;
            }
        }
        dropped
    });
    // Outside the borrow: dropping a store notes its freed memory bytes.
    for generation in dropped {
        let accounted = unsafe { &*generation.get() }.accounted.replace(0);
        drop(generation);
        super::native_gc::release_store_bytes(accounted);
    }
}

/// Outcome of `begin_generation`.
pub(super) enum Begin {
    /// The idle current store and engine were dropped and replaced.
    Replaced,
    /// The current generation is still used by handles or leases: it was
    /// retired (dropped once they are gone) and a fresh one is current.
    Retired,
    /// A host operation or import callback is active: nothing changed.
    Busy,
}

/// Start a new generation: later objects use a fresh engine and store.
pub(super) fn begin_generation() -> Begin {
    if !quiet() {
        return Begin::Busy;
    }
    sweep_retired();
    let previous = current();
    let fresh = new_generation();
    if previous.idle() {
        let replaced = GENERATIONS.with(|generations| {
            let mut generations = generations.borrow_mut();
            let last = generations.len() - 1;
            std::mem::replace(&mut generations[last], fresh)
        });
        let accounted = unsafe { &*replaced.get() }.accounted.replace(0);
        drop(replaced);
        super::native_gc::release_store_bytes(accounted);
        Begin::Replaced
    } else {
        previous.get().retired.set(true);
        GENERATIONS.with(|generations| generations.borrow_mut().push(fresh));
        Begin::Retired
    }
}

/// Live generations (current included).
pub(super) fn generation_count() -> usize {
    GENERATIONS.with(|generations| generations.borrow().len())
}

/// Every generation is idle (no handle or lease anywhere).
pub(super) fn all_idle() -> bool {
    GENERATIONS.with(|generations| {
        generations
            .borrow()
            .iter()
            .all(|generation| Gen(generation.get()).idle())
    })
}

/// Replacing the complete Store is the only resource reclamation API provided
/// by stock wasmi's monotonic arenas. Handles and active frames MUST be empty.
pub(super) fn reset_agent() -> bool {
    if !quiet() || !all_idle() {
        return false;
    }
    let old = GENERATIONS.with(|generations| {
        std::mem::replace(&mut *generations.borrow_mut(), vec![new_generation()])
    });
    drop(old);
    true
}

/// Code-only observer installation is allowed only before any memory birth.
/// Installing the same observer again (each realm installs the custody) is a
/// no-op: every generation's store got it at birth.
pub(super) fn install_memory_observer(observer: &'static wasmi::NativeMemoryObserver) -> bool {
    if !quiet() {
        return false;
    }
    if MEMORY_OBSERVER
        .with(Cell::get)
        .is_some_and(|installed| std::ptr::eq(installed, observer))
    {
        return true;
    }
    if generation_count() != 1 {
        return false;
    }
    let generation = current();
    let installed = unsafe {
        (*generation.0)
            .store
            .perry_install_memory_observer(observer)
    };
    if installed {
        MEMORY_OBSERVER.with(|slot| slot.set(Some(observer)));
    }
    installed
}

/// A reference epoch over every generation: equal values mean no store's
/// reference graph changed and no generation was added or dropped since. 0
/// when some store is unavailable (a genuine aliasing attempt).
pub(super) fn ref_epoch() -> u64 {
    let generations: Vec<Gen> =
        GENERATIONS.with(|generations| generations.borrow().iter().map(|g| Gen(g.get())).collect());
    let mut changed = EPOCH_GENERATIONS.with(|seen| *seen.borrow() != generations);
    for &generation in &generations {
        let Some(epoch) = with_generation(generation, |runtime| {
            runtime.store.as_context().perry_ref_epoch()
        }) else {
            return 0;
        };
        if generation.get().seen_epoch.replace(epoch) != epoch {
            changed = true;
        }
    }
    if changed {
        EPOCH_GENERATIONS.with(|seen| *seen.borrow_mut() = generations);
        EPOCH.with(|epoch| epoch.set(epoch.get().wrapping_add(1).max(1)));
    }
    EPOCH.with(Cell::get)
}
