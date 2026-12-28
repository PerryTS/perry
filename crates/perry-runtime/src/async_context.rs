//! AsyncLocalStorage context propagation support.
//!
//! This module owns the thread-local execution context used by
//! `node:async_hooks` AsyncLocalStorage. The stdlib module mutates the active
//! context; async schedulers snapshot it when work is queued and restore it
//! while the callback runs.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::gc::{RuntimeHandle, RuntimeHandleScope};
pub(crate) mod job_domain;
pub use job_domain::JobDomainToken;

#[derive(Clone, Default)]
pub struct AsyncContextSnapshot {
    entries: Vec<AsyncContextEntry>,
    job_domain: Option<JobDomainToken>,
    /// SNAP census: the init that enqueued the job this snapshot belongs to
    /// (stamped at enqueue; a job runs as that init).
    #[cfg(perry_gc_instruments)]
    pub(crate) snap_init: u32,
}

/// A native context vector in an ordinary young, movable GC holder. The
/// holder has no root registry: a Promise/task/resource must own its edge. One
/// that dies young releases its vector in the copying minor
/// (`arena/owned_stores.rs`), an older one in the sweep's finalize hook.
#[repr(C)]
pub(crate) struct AsyncSnapshotHolder {
    /// Reserved receiver word: +4 must stay below the ShapeId range (rule 3).
    _receiver_word: u64,
    pub(crate) snapshot: AsyncContextSnapshot,
}

pub(crate) fn alloc_snapshot_holder(snapshot: AsyncContextSnapshot) -> *mut AsyncSnapshotHolder {
    alloc_snapshot_holder_in::<false>(snapshot)
}

/// `OLD` births a tenured holder, for fixtures that plant an old population.
pub(crate) fn alloc_snapshot_holder_in<const OLD: bool>(
    snapshot: AsyncContextSnapshot,
) -> *mut AsyncSnapshotHolder {
    // Callers publish under a no-move scope; the native input snapshot is not
    // an independent registered root during this bounded native-only store.
    let _no_move = crate::gc::GcSuppressScope::new();
    let size = std::mem::size_of::<AsyncSnapshotHolder>();
    let align = std::mem::align_of::<AsyncSnapshotHolder>();
    let cell = if OLD {
        crate::arena::arena_alloc_gc_old_born_tenured(
            size,
            align,
            crate::gc::GC_TYPE_ASYNC_SNAPSHOT,
        )
    } else {
        crate::arena::arena_alloc_gc(size, align, crate::gc::GC_TYPE_ASYNC_SNAPSHOT)
    } as *mut AsyncSnapshotHolder;
    crate::arena::note_young_owned_store(cell.cast());
    unsafe {
        // GC_STORE_AUDIT(EXTERNAL_BARRIERED): allocate_snapshot_holder holds GcSuppressScope across allocation and publication; every snapshot store word is visited by runtime_write_barrier_external_slot(cell, slot, bits) before scope exit (async_context.rs37-69).
        std::ptr::write(
            cell,
            AsyncSnapshotHolder {
                _receiver_word: 0,
                snapshot,
            },
        );
        for_each_snapshot_store_slot(&mut (*cell).snapshot, &mut |slot| {
            crate::gc::runtime_write_barrier_external_slot(
                cell as usize,
                slot as usize,
                (*slot).to_bits(),
            );
        });
    }
    cell
}

/// Move hook: the copy owns the native vector now; the abandoned original is
/// left empty so no later sweep or exit walk releases it a second time. The
/// forwarding word covers payload bytes 0..8 only (the reserved receiver word).
pub(crate) unsafe fn snapshot_holder_moved_for_gc(old_user: usize, new_user: usize) {
    if old_user == new_user {
        return;
    }
    let old = old_user as *mut AsyncSnapshotHolder;
    // GC_STORE_AUDIT(POINTER_FREE): Move hook replaces abandoned old.snapshot with AsyncContextSnapshot::default (empty Vec), removing ownership/edges after copy. It introduces no managed pointer; note_owned_store_copied records the new owner.
    std::ptr::write(
        std::ptr::addr_of_mut!((*old).snapshot),
        AsyncContextSnapshot::default(),
    );
    crate::arena::note_owned_store_copied(new_user);
}

/// Sweep and thread exit share an idempotent release: swept headers can still
/// be encountered in the arena's existing exit walk before their reuse.
pub(crate) unsafe fn finalize_snapshot_holder(cell: *mut AsyncSnapshotHolder) {
    drop(std::mem::take(&mut (*cell).snapshot));
}

impl AsyncContextSnapshot {
    /// The snapshot of a job without entries enqueued outside any guest task.
    #[inline(always)]
    pub(crate) fn default_for_job() -> Self {
        Self {
            entries: Vec::new(),
            job_domain: None,
            #[cfg(perry_gc_instruments)]
            snap_init: crate::snap_census::job_owner(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.job_domain.is_none()
    }
}

#[derive(Clone)]
struct AsyncContextEntry {
    token: Arc<AsyncLocalStorageTokenInner>,
    generation: u64,
    stores: Vec<f64>,
}

struct AsyncLocalStorageTokenInner {
    generation: AtomicU64,
}

/// Native, pointer-free identity carried by an AsyncLocalStorage payload.
/// Snapshots clone the Arc, so `disable()` can invalidate already-captured
/// active descendants without a handle->generation registry.
#[derive(Clone)]
pub struct AsyncLocalStoragePayload {
    token: Arc<AsyncLocalStorageTokenInner>,
}
/// One `Arc` of an atomic counter: the drop is a reference count.
impl crate::native_payload::Payload for AsyncLocalStoragePayload {
    const RELEASE: crate::native_payload::ReleaseKind = crate::native_payload::ReleaseKind::Leaf;
}

impl Default for AsyncLocalStoragePayload {
    fn default() -> Self {
        Self {
            token: Arc::new(AsyncLocalStorageTokenInner {
                generation: AtomicU64::new(0),
            }),
        }
    }
}

impl AsyncLocalStoragePayload {
    pub fn token(&self) -> i64 {
        Arc::as_ptr(&self.token) as i64
    }
}
fn install_noop(_proto: &mut crate::native_payload::PayloadPrototype) {}
static ASYNC_LOCAL_STORAGE_PAYLOAD_FAMILY: crate::native_payload::NativePayloadFamily =
    crate::native_payload::NativePayloadFamily {
        class_id: crate::native_class_ids::ASYNC_LOCAL_STORAGE_LEGACY,
        name: "AsyncLocalStorage",
        constructor_export: Some(("async_hooks", "AsyncLocalStorage")),
        constructor_length: 0,
        links_owner: false,
        install_prototype: install_noop,
    };
/// Resolve an AsyncLocalStorage ordinary object (including a subclass) to the
/// native context token used by runtime-owned diagnostics-channel helpers.
pub fn token_from_storage_value(value: f64) -> Option<i64> {
    unsafe {
        crate::native_payload::payload_mut_attached::<AsyncLocalStoragePayload>(
            value,
            &ASYNC_LOCAL_STORAGE_PAYLOAD_FAMILY,
        )
        .ok()
        .map(|payload| payload.token())
    }
}
// `perry_thread_local!`, not `thread_local!`: a landing pad reaches this
// through `unwind_context_guards`, and `js_eh_pad_enter` is a Leaf. std's
// `LocalKey::with` reads the value through the key's accessor *pointer*;
// wherever rustc leaves a `with` instantiation out of line (prod's 16 codegen
// units do), that is an indirect call the GC call-effects analyzer must treat
// as reaching JS. `HotKey::with` is `#[inline(always)]`, and its only indirect
// call is the audited cold `resolve`.
crate::perry_thread_local! {
    static ACTIVE_CONTEXT: RefCell<AsyncContextSnapshot> = const { RefCell::new(AsyncContextSnapshot { entries: Vec::new(), job_domain: None, #[cfg(perry_gc_instruments)] snap_init: 0 }) };
}

unsafe fn token_ref(token: i64) -> &'static AsyncLocalStorageTokenInner {
    &*(token as *const AsyncLocalStorageTokenInner)
}

unsafe fn clone_token(token: i64) -> Arc<AsyncLocalStorageTokenInner> {
    let ptr = token as *const AsyncLocalStorageTokenInner;
    Arc::increment_strong_count(ptr);
    Arc::from_raw(ptr)
}

fn token_generation(token: i64) -> u64 {
    unsafe { token_ref(token).generation.load(Ordering::Acquire) }
}

fn entry_matches(entry: &AsyncContextEntry, token: i64, generation: u64) -> bool {
    Arc::as_ptr(&entry.token) as i64 == token && entry.generation == generation
}

fn discard_disabled_entries(snapshot: &mut AsyncContextSnapshot) {
    // Most jobs carry no ALS entries: nothing to test, no retain loop.
    if snapshot.entries.is_empty() {
        return;
    }
    snapshot
        .entries
        .retain(|entry| entry.generation == entry.token.generation.load(Ordering::Acquire));
}

/// The running code has no AsyncLocalStorage entry and belongs to no guest
/// task: [`capture_context`] would answer the default snapshot, and a job
/// enqueued now needs no `prepare_job_enqueue`.
#[inline(always)]
pub(crate) fn active_is_default() -> bool {
    ACTIVE_CONTEXT.with(|ctx| ctx.borrow().is_empty())
}

/// The running code belongs to no guest task.
#[inline(always)]
pub(crate) fn outside_guest_tasks() -> bool {
    ACTIVE_CONTEXT.with(|ctx| ctx.borrow().job_domain.is_none())
}

pub fn capture_context() -> AsyncContextSnapshot {
    ACTIVE_CONTEXT.with(|ctx| ctx.borrow().clone())
}

pub fn enter_context(snapshot: &AsyncContextSnapshot) -> AsyncContextSnapshot {
    enter_owned_context(snapshot.clone())
}

/// Install a scheduler-owned snapshot without cloning either vector. The
/// caller publishes the displaced snapshot in its existing scanned,
/// throw-safe restore stack before running JavaScript. These native vector
/// moves and token-generation checks cannot collect.
pub(crate) fn enter_owned_context(mut snapshot: AsyncContextSnapshot) -> AsyncContextSnapshot {
    discard_disabled_entries(&mut snapshot);
    ACTIVE_CONTEXT.with(|ctx| {
        let mut ctx = ctx.borrow_mut();
        // ALS snapshots restore values, never the canonical task executing JS.
        snapshot.job_domain = ctx.job_domain.clone();
        std::mem::replace(&mut *ctx, snapshot)
    })
}

/// The tail of a job that ran in the active context: drop the entries the job
/// left there (an `enterWith`), as restoring the empty context it found does.
#[inline]
pub(crate) fn clear_entries_left_by_job() {
    ActiveContextCell::resolve().clear_entries_left_by_job();
}

/// This thread's `ACTIVE_CONTEXT`, resolved once. The microtask runner resolves
/// it on entry to a drain instead of on every job: a thread-local's address is
/// fixed for the life of its thread, and the handle never leaves the drain's
/// frame (it is neither `Send` nor stored).
#[derive(Clone, Copy)]
pub(crate) struct ActiveContextCell(*const RefCell<AsyncContextSnapshot>);

impl ActiveContextCell {
    #[inline(always)]
    pub(crate) fn resolve() -> Self {
        Self(ACTIVE_CONTEXT.with(|ctx| ctx as *const RefCell<AsyncContextSnapshot>))
    }

    #[inline(always)]
    fn cell(&self) -> &RefCell<AsyncContextSnapshot> {
        // SAFETY: the address of this thread's ACTIVE_CONTEXT, used on this thread.
        unsafe { &*self.0 }
    }

    /// A job whose snapshot has no entries, entered while the active context
    /// has none either, runs in the active context unchanged:
    /// `enter_owned_context` would install an empty context carrying the
    /// active job domain.
    #[inline(always)]
    pub(crate) fn job_runs_here(&self, snapshot: &AsyncContextSnapshot) -> bool {
        snapshot.entries.is_empty() && self.cell().borrow().entries.is_empty()
    }

    /// See [`clear_entries_left_by_job`].
    #[inline(always)]
    pub(crate) fn clear_entries_left_by_job(&self) {
        let mut active = self.cell().borrow_mut();
        if !active.entries.is_empty() {
            active.entries = Vec::new();
        }
    }
}

pub fn restore_context(mut snapshot: AsyncContextSnapshot) {
    ACTIVE_CONTEXT.with(|ctx| {
        let mut active = ctx.borrow_mut();
        // No JS store changes in an empty-to-empty restore. The current
        // canonical task identity stays in place, including when the saved
        // snapshot came from a different native job domain.
        if snapshot.entries.is_empty() && active.entries.is_empty() {
            return;
        }
        discard_disabled_entries(&mut snapshot);
        snapshot.job_domain = active.job_domain.clone();
        *active = snapshot;
    });
}

// ---------------------------------------------------------------------------
// AsyncLocalStorage provider ABI
// ---------------------------------------------------------------------------
//
// These entry points deliberately keep the active context and its throw guards
// in perry-runtime.  An app-only dylib calls the AsyncLocalStorage methods in a
// separately loaded perry-stdlib provider, while promises, timers and
// microtasks snapshot context in the runtime provider.  Calling this module's
// Rust-private symbols directly from perry-stdlib either makes that provider
// fail eager relocation or makes it link a second runtime whose thread-local
// ACTIVE_CONTEXT is invisible to the schedulers.  The C ABI is therefore the
// ownership boundary: every image resolves these calls to the one runtime
// provider loaded by the host.

/// Enter an `AsyncLocalStorage#run` scope and register its throw-safe restore.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_context_als_run_enter(token: i64, store: f64) {
    push_store(token, store);
    push_context_guard(ContextGuardAction::PopStore(AsyncLocalStoragePayload {
        token: unsafe { clone_token(token) },
    }));
}

/// Enter an `AsyncLocalStorage#exit` scope and register its throw-safe restore.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_context_als_exit_enter(token: i64) {
    let lease = AsyncLocalStoragePayload {
        token: unsafe { clone_token(token) },
    };
    let saved = take_store(token);
    push_context_guard(ContextGuardAction::RestoreStores(lease, saved));
}

/// Leave the most recently entered ALS `run`/`exit` scope normally.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_context_als_scope_leave() {
    if let Some(action) = pop_context_guard() {
        apply_context_guard(action);
    }
}

/// Return the current store for one ALS instance, or JavaScript `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_context_als_get_store(token: i64) -> f64 {
    get_store(token).unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Implement `AsyncLocalStorage#enterWith` in the runtime-owned context.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_context_als_enter_with(token: i64, store: f64) {
    enter_with(token, store);
}

/// Remove one ALS instance from the runtime-owned active context.
#[unsafe(no_mangle)]
pub extern "C" fn js_async_context_als_clear(token: i64) {
    clear_store(token);
}

pub fn push_store(token: i64, store: f64) {
    let generation = token_generation(token);
    ACTIVE_CONTEXT.with(|ctx| {
        let mut ctx = ctx.borrow_mut();
        ctx.entries.retain(|entry| {
            Arc::as_ptr(&entry.token) as i64 != token || entry.generation == generation
        });
        if let Some(entry) = ctx
            .entries
            .iter_mut()
            .find(|entry| entry_matches(entry, token, generation))
        {
            entry.stores.push(store);
        } else {
            ctx.entries.push(AsyncContextEntry {
                token: unsafe { clone_token(token) },
                generation,
                stores: vec![store],
            });
        }
    });
}

pub fn pop_store(token: i64) {
    let generation = token_generation(token);
    ACTIVE_CONTEXT.with(|ctx| {
        let mut ctx = ctx.borrow_mut();
        if let Some(index) = ctx
            .entries
            .iter()
            .position(|entry| entry_matches(entry, token, generation))
        {
            ctx.entries[index].stores.pop();
            if ctx.entries[index].stores.is_empty() {
                ctx.entries.remove(index);
            }
        }
    });
}

pub fn get_store(token: i64) -> Option<f64> {
    let generation = token_generation(token);
    ACTIVE_CONTEXT.with(|ctx| {
        ctx.borrow()
            .entries
            .iter()
            .find(|entry| entry_matches(entry, token, generation))
            .and_then(|entry| entry.stores.last().copied())
    })
}

/// Replace the current store for `handle` (top of its stack) without growing
/// the stack, pushing only when the handle has no active store. This is
/// `AsyncLocalStorage#enterWith` semantics: Node's AsyncContextFrame `set`
/// swaps the storage's value in the current frame, so a surrounding `run()`
/// (which saves/restores exactly one slot for its own handle) still restores
/// the pre-`run` value on exit (#788, differential case 21).
pub fn set_store(token: i64, store: f64) {
    let generation = token_generation(token);
    ACTIVE_CONTEXT.with(
        #[inline(never)]
        |ctx| {
            let mut ctx = ctx.borrow_mut();
            ctx.entries.retain(|entry| {
                Arc::as_ptr(&entry.token) as i64 != token || entry.generation == generation
            });
            if let Some(entry) = ctx
                .entries
                .iter_mut()
                .find(|entry| entry_matches(entry, token, generation))
            {
                if let Some(slot) = entry.stores.last_mut() {
                    *slot = store;
                } else {
                    entry.stores.push(store);
                }
            } else {
                ctx.entries.push(AsyncContextEntry {
                    token: unsafe { clone_token(token) },
                    generation,
                    stores: vec![store],
                });
            }
        },
    );
}

pub fn enter_with(token: i64, store: f64) {
    set_store(token, store);
}

/// Deferred context-restore action for a scope (`AsyncLocalStorage#run`/
/// `#exit`, `AsyncResource#runInAsyncScope`) whose callback may throw.
/// A throw skips the normal restore code, so each scope records its restore
/// action here (tagged with the frame mark of the scope's owner) and the
/// catching landing pad applies every action belonging to frames the throw
/// abandoned (#788, differential cases 10/25; `crate::exception::marks`).
pub enum ContextGuardAction {
    /// `run()`: pop the one store slot the scope pushed for its handle.
    PopStore(AsyncLocalStoragePayload),
    /// `exit()`: restore the handle's store stack removed at entry.
    RestoreStores(AsyncLocalStoragePayload, Option<(u64, Vec<f64>)>),
    /// `runInAsyncScope()` / snapshot trampoline: restore the full snapshot.
    RestoreSnapshot(AsyncContextSnapshot),
    /// Native-only canonical task identity; no JS pointers live in this token.
    RestoreJobDomain(Option<JobDomainToken>),
    /// Silently pop one async_hooks execution-id frame (no `after` hook
    /// callbacks: arbitrary JS must not run in a landing pad).
    RestoreExecutionIds,
    /// Test witness: an action with no effect.
    #[cfg(test)]
    TestNoop,
}

// `perry_thread_local!` for the reason given at `ACTIVE_CONTEXT`.
/// A field of the per-thread record of frame-marked stacks
/// ([`crate::exception::marks::CatchStacks`]).
static CONTEXT_GUARDS: crate::exception::marks::CatchStackKey<ContextGuardAction> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.context_guards);

/// Register `action` for the scope the calling frame owns (or, called from a
/// helper the owner calls directly, the owner's: see
/// `crate::exception::frame_mark`).
#[inline(always)]
pub fn push_context_guard(action: ContextGuardAction) {
    push_context_guard_at(crate::exception::frame_mark(), action);
}

/// Register `action` for the scope owned by the frame `mark` names.
pub fn push_context_guard_at(mark: usize, action: ContextGuardAction) {
    CONTEXT_GUARDS.with(|guards| {
        guards.borrow_mut().push(mark, action);
    });
}

#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn context_guard_depth() -> usize {
    CONTEXT_GUARDS.with(|guards| guards.borrow().len())
}

/// Pop the most recent guard without applying it. The caller either applies
/// it (normal scope exit) or discards it (the restore already happened by
/// other means).
pub fn pop_context_guard() -> Option<ContextGuardAction> {
    CONTEXT_GUARDS.with(|guards| guards.borrow_mut().pop())
}

pub fn apply_context_guard(action: ContextGuardAction) {
    match action {
        ContextGuardAction::PopStore(lease) => pop_store(lease.token()),
        ContextGuardAction::RestoreStores(lease, stores) => restore_store(lease.token(), stores),
        ContextGuardAction::RestoreSnapshot(snapshot) => restore_context(snapshot),
        ContextGuardAction::RestoreJobDomain(domain) => {
            job_domain::replace_current(domain);
        }
        ContextGuardAction::RestoreExecutionIds => {
            crate::async_hook_slots::unwind_execution_scope()
        }
        #[cfg(test)]
        ContextGuardAction::TestNoop => {}
    }
}

/// Called from a landing pad at stack pointer `sp`: apply (newest-first)
/// every guard owned by a frame below `sp` — those scopes' normal restore
/// code was abandoned by the throw. Guards of the catching frame and its
/// callers belong to still-live scopes and stay.
pub(crate) fn unwind_context_guards(sp: usize) {
    loop {
        let action = CONTEXT_GUARDS.with(|guards| {
            let mut guards = guards.borrow_mut();
            let keep = guards.unwound_len(sp);
            (guards.len() > keep).then(|| guards.pop()).flatten()
        });
        match action {
            Some(action) => apply_context_guard(action),
            None => break,
        }
    }
}

pub(crate) fn check_context_guard_marks(sp: usize) {
    CONTEXT_GUARDS.with(
        #[inline(never)]
        |guards| crate::exception::marks::check_marks(guards.borrow().marks(), sp, "async_context"),
    );
}

fn scan_context_guard_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CONTEXT_GUARDS.with(|guards| {
        for action in guards.borrow_mut().iter_mut() {
            match action {
                ContextGuardAction::PopStore(_)
                | ContextGuardAction::RestoreExecutionIds
                | ContextGuardAction::RestoreJobDomain(_) => {}
                #[cfg(test)]
                ContextGuardAction::TestNoop => {}
                ContextGuardAction::RestoreStores(_, stores) => {
                    if let Some((_, stores)) = stores {
                        for store in stores.iter_mut() {
                            visitor.visit_nanbox_f64_slot(store);
                        }
                    }
                }
                ContextGuardAction::RestoreSnapshot(snapshot) => {
                    scan_snapshot_roots_mut(snapshot, visitor);
                }
            }
        }
    });
}

pub fn clear_store(token: i64) {
    // `disable()` invalidates descendants captured from a currently-active
    // store, but Node leaves already-captured work alone when the storage is
    // disabled after its `run()` scope has returned.  Generation-bump only in
    // the former case so another ALS in the same pending snapshot is not
    // disturbed either.
    let was_active = ACTIVE_CONTEXT.with(|ctx| {
        ctx.borrow()
            .entries
            .iter()
            .any(|entry| Arc::as_ptr(&entry.token) as i64 == token)
    }) || CONTEXT_GUARDS.with(|guards| {
        guards.borrow().iter().any(|action| {
            matches!(
                action,
                ContextGuardAction::RestoreStores(saved_token, Some(_))
                    if saved_token.token() == token
            )
        })
    });
    if was_active {
        unsafe { token_ref(token) }
            .generation
            .fetch_add(1, Ordering::AcqRel);
    }
    remove_store(token);
}

fn remove_store(token: i64) {
    ACTIVE_CONTEXT.with(
        #[inline(never)]
        |ctx| {
            ctx.borrow_mut()
                .entries
                .retain(|entry| Arc::as_ptr(&entry.token) as i64 != token);
        },
    );
}

pub fn take_store(token: i64) -> Option<(u64, Vec<f64>)> {
    let generation = token_generation(token);
    ACTIVE_CONTEXT.with(|ctx| {
        let mut ctx = ctx.borrow_mut();
        ctx.entries
            .iter()
            .position(|entry| entry_matches(entry, token, generation))
            .map(|index| {
                let entry = ctx.entries.remove(index);
                (entry.generation, entry.stores)
            })
    })
}

/// Restore a previously removed store stack for one ALS handle.
///
/// `take_store` returns `Some` only for an existing entry, and live entries are
/// kept non-empty by `pop_store`. The empty guard below is defensive for manual
/// callers and prevents inert context entries from accumulating.
pub fn restore_store(token: i64, stores: Option<(u64, Vec<f64>)>) {
    remove_store(token);
    if let Some((generation, stores)) = stores {
        if !stores.is_empty() && generation == token_generation(token) {
            ACTIVE_CONTEXT.with(|ctx| {
                ctx.borrow_mut().entries.push(AsyncContextEntry {
                    token: unsafe { clone_token(token) },
                    generation,
                    stores,
                });
            });
        }
    }
}

/// The child-slot contract shared by root snapshots and owner-held snapshots.
pub(crate) fn for_each_snapshot_store_slot(
    snapshot: &mut AsyncContextSnapshot,
    visit: &mut dyn FnMut(*mut f64),
) {
    for entry in &mut snapshot.entries {
        for store in &mut entry.stores {
            visit(store);
        }
    }
}

pub fn scan_snapshot_roots_mut(
    snapshot: &mut AsyncContextSnapshot,
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
) {
    for entry in &mut snapshot.entries {
        for store in &mut entry.stores {
            visitor.visit_nanbox_f64_slot(store);
        }
    }
}

pub(crate) fn scan_snapshot_roots_mut_step(
    snapshot: &mut AsyncContextSnapshot,
    visitor: &mut crate::gc::RuntimeRootVisitor<'_>,
    entry_cursor: &mut usize,
    store_cursor: &mut usize,
    remaining: &mut usize,
) -> bool {
    while *remaining > 0 && *entry_cursor < snapshot.entries.len() {
        let entry = &mut snapshot.entries[*entry_cursor];
        while *remaining > 0 && *store_cursor < entry.stores.len() {
            visitor.visit_nanbox_f64_slot(&mut entry.stores[*store_cursor]);
            *store_cursor += 1;
            *remaining -= 1;
        }
        if *store_cursor < entry.stores.len() {
            return false;
        }
        *entry_cursor += 1;
        *store_cursor = 0;
    }
    *entry_cursor >= snapshot.entries.len()
}

pub fn scan_active_context_roots(mark: &mut dyn FnMut(f64)) {
    let mut visitor = crate::gc::RuntimeRootVisitor::for_copy(mark);
    ACTIVE_CONTEXT.with(|ctx| {
        scan_snapshot_roots_mut(&mut ctx.borrow_mut(), &mut visitor);
    });
    scan_context_guard_roots_mut(&mut visitor);
}

pub fn scan_active_context_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    ACTIVE_CONTEXT.with(|ctx| {
        scan_snapshot_roots_mut(&mut ctx.borrow_mut(), visitor);
    });
    scan_context_guard_roots_mut(visitor);
}

pub struct AsyncContextSnapshotRoots<'scope> {
    stores: Vec<RuntimeHandle<'scope>>,
}

pub fn root_snapshot<'scope>(
    scope: &'scope RuntimeHandleScope,
    snapshot: &AsyncContextSnapshot,
) -> AsyncContextSnapshotRoots<'scope> {
    let stores = snapshot
        .entries
        .iter()
        .flat_map(|entry| entry.stores.iter())
        .map(|store| scope.root_nanbox_f64(*store))
        .collect();
    AsyncContextSnapshotRoots { stores }
}

pub fn refresh_snapshot_from_roots(
    snapshot: &mut AsyncContextSnapshot,
    roots: &AsyncContextSnapshotRoots<'_>,
) {
    let mut handles = roots.stores.iter();
    for entry in &mut snapshot.entries {
        for store in &mut entry.stores {
            if let Some(handle) = handles.next() {
                *store = handle.get_nanbox_f64();
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn test_snapshot_with_store(store: f64) -> AsyncContextSnapshot {
    let payload = AsyncLocalStoragePayload::default();
    AsyncContextSnapshot {
        job_domain: None,
        entries: vec![AsyncContextEntry {
            generation: token_generation(payload.token()),
            token: payload.token,
            stores: vec![store],
        }],
        ..Default::default()
    }
}

#[cfg(test)]
pub(crate) fn test_snapshot_first_store(snapshot: &AsyncContextSnapshot) -> Option<f64> {
    snapshot
        .entries
        .first()
        .and_then(|entry| entry.stores.first().copied())
}

#[cfg(test)]
pub(crate) fn test_snapshot_token_lifetime(
    snapshot: &AsyncContextSnapshot,
) -> impl Fn() -> bool + use<> {
    let token = Arc::downgrade(&snapshot.entries[0].token);
    move || token.strong_count() != 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn discard_drops_disabled_entries_and_tolerates_an_empty_snapshot() {
        std::thread::spawn(|| {
            let storage = AsyncLocalStoragePayload::default();
            set_store(storage.token(), 1.0);
            let mut snapshot = capture_context();
            assert_eq!(snapshot.entries.len(), 1);
            unsafe { token_ref(storage.token()) }
                .generation
                .fetch_add(1, Ordering::AcqRel);
            discard_disabled_entries(&mut snapshot);
            assert!(
                snapshot.entries.is_empty(),
                "a disabled entry must be dropped"
            );
            discard_disabled_entries(&mut snapshot);
            assert!(snapshot.entries.is_empty());
        })
        .join()
        .unwrap();
    }

    use super::*;

    #[test]
    fn empty_context_restore_checks_both_actual_slot_lists() {
        let storage = AsyncLocalStoragePayload::default();
        let original = enter_owned_context(AsyncContextSnapshot::default());
        set_store(storage.token(), 71.0);
        let occupied = enter_owned_context(AsyncContextSnapshot::default());
        assert_eq!(get_store(storage.token()), None);
        restore_context(occupied);
        assert_eq!(get_store(storage.token()), Some(71.0));
        restore_context(AsyncContextSnapshot::default());
        assert_eq!(get_store(storage.token()), None);
        restore_context(original);
    }

    #[test]
    fn empty_context_restore_preserves_canonical_job_domain() {
        let current = job_domain::JobDomain::new();
        let other = job_domain::JobDomain::new();
        current.run(|| {
            let foreign = other.run(capture_context);
            assert!(foreign.entries.is_empty());
            restore_context(foreign);
            assert!(current.is_current());
            restore_context(AsyncContextSnapshot::default());
            assert!(current.is_current());
        });
    }

    #[test]
    fn owned_task_context_keeps_displaced_stores_and_filters_disabled_tokens() {
        let storage = AsyncLocalStoragePayload::default();
        let token = storage.token();
        set_store(token, 1.0);
        let outer = capture_context();
        set_store(token, 2.0);
        let queued = capture_context();
        restore_context(outer);

        let previous = enter_owned_context(queued.clone());
        assert_eq!(get_store(token), Some(2.0));
        set_store(token, 3.0);
        restore_context(previous);
        assert_eq!(get_store(token), Some(1.0));

        // disable invalidates an already queued task, including after an
        // intervening task changed its own active context.
        clear_store(token);
        let previous = enter_owned_context(queued);
        assert_eq!(get_store(token), None);
        restore_context(previous);
        assert!(capture_context().is_empty());
    }

    #[test]
    fn disabling_storage_inside_a_scope_keeps_its_restore_token_alive() {
        for exit_scope in [false, true] {
            let storage = AsyncLocalStoragePayload::default();
            let token = storage.token();
            let weak = Arc::downgrade(&storage.token);
            if exit_scope {
                js_async_context_als_enter_with(token, 1.0);
                js_async_context_als_exit_enter(token);
            } else {
                js_async_context_als_run_enter(token, 1.0);
            }
            js_async_context_als_clear(token);
            drop(storage);
            assert!(
                weak.upgrade().is_some(),
                "restore action owns an in-flight lease"
            );
            js_async_context_als_scope_leave();
            assert!(
                weak.upgrade().is_none(),
                "the last scope releases the token"
            );
            assert!(capture_context().is_empty());
        }
    }

    #[test]
    fn als_provider_abi_keeps_nested_run_and_exit_scopes_balanced() {
        let storage = AsyncLocalStoragePayload::default();
        let handle = storage.token();
        js_async_context_als_clear(handle);
        js_async_context_als_enter_with(handle, 1.0);

        js_async_context_als_run_enter(handle, 2.0);
        assert_eq!(js_async_context_als_get_store(handle), 2.0);
        js_async_context_als_scope_leave();
        assert_eq!(js_async_context_als_get_store(handle), 1.0);

        js_async_context_als_exit_enter(handle);
        assert_eq!(
            js_async_context_als_get_store(handle).to_bits(),
            crate::value::TAG_UNDEFINED
        );
        js_async_context_als_scope_leave();
        assert_eq!(js_async_context_als_get_store(handle), 1.0);

        js_async_context_als_clear(handle);
        assert_eq!(
            js_async_context_als_get_store(handle).to_bits(),
            crate::value::TAG_UNDEFINED
        );
    }
}

/// Apply every displaced context above the lexical prefix, newest first.
#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn restore_context_guard_depth(depth: usize) {
    debug_assert!(depth <= context_guard_depth());
    loop {
        let action = CONTEXT_GUARDS.with(|guards| {
            let mut guards = guards.borrow_mut();
            (guards.len() > depth).then(|| guards.pop()).flatten()
        });
        match action {
            Some(action) => apply_context_guard(action),
            None => break,
        }
    }
}
