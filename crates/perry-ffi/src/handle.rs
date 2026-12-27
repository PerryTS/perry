//! Handle registry — opaque integer IDs for Rust objects that
//! survive across the FFI boundary.
//!
//! Most non-trivial wrappers (mysql2 connection pools, ws clients,
//! ioredis pipelines, even simple ones like lru-cache) need to
//! hand a long-lived Rust object to TypeScript and get it back
//! later. We can't pass Rust ownership directly across `extern "C"`
//! — the runtime can't drop a `Box<MyType>` because it doesn't know
//! `MyType`'s vtable. Instead we register the object in a global
//! [`DashMap`], return a small integer handle to TypeScript, and
//! every method call comes back through the FFI with the handle
//! plus a type-aware downcast.
//!
//! # Layout
//!
//! Single process-wide [`DashMap`] keyed by [`Handle`] (a `i64`).
//! A fresh `i64` is allocated under the native state mutex from a counter starting at
//! 1 — `0` is reserved as `INVALID_HANDLE` so `register_handle` can
//! never produce a falsy value (matches JS truthiness semantics
//! for type checks like `if (handle)`). Visible ids stop before
//! `0x40000`; the pointer-tagged small-handle band above that is
//! reserved for Web Fetch and proxy handles.
//!
//! Ids freed by [`drop_handle`] / [`take_handle`] are parked on a
//! bounded freelist and handed back out by [`register_handle`]
//! before the counter advances, so a handle-per-request workload
//! consumes ids in proportion to its *concurrent* live count rather
//! than its *cumulative* allocation count — while reclaimed ids fit
//! within the bounded freelist. Frees beyond [`FREE_HANDLES_CAP`]
//! are intentionally discarded, so a burst larger than the cap can
//! still advance the fresh-id counter and consume fresh ids. Ids are
//! therefore reused over time but a given id is unique among the
//! handles live at any instant — a recycled id is only parked after
//! its prior entry was removed from the map.
//!
//! A removed payload first enters native quarantine. Reuse requires a later
//! drain, any deadline to have elapsed, and zero wrapper/operation leases.
//! Slot identity is `(registry domain, registration serial, numeric id)`; the
//! numeric provider ABI stays unchanged. Pending insertion and retiring removal
//! run outside the state mutex while their slots remain unavailable for reuse.
//!
//! perry-stdlib has its own copy of this same registry (in
//! `crates/perry-stdlib/src/common/handle.rs`). They are separate
//! integer spaces — perry-ffi-allocated handles cannot be looked
//! up via perry-stdlib's `get_handle`, and vice versa. Programs
//! that link both registries (e.g. via the well-known flip) just
//! end up with two `DashMap` statics; each wrapper consults the
//! registry it was compiled against. Values returned to JS can still collide
//! at the runtime dispatch layer if two subsystems expose the same
//! `POINTER_TAG | id` bits, so handle families that participate in generic
//! property/method dispatch reserve disjoint visible id ranges.
//!
//! # Safety
//!
//! Each payload lives in its own [`NativePayloadCell`], shared by `Arc`
//! between the map and in-flight lookups. A lookup clones the `Arc` and
//! releases the map's shard lock before any caller code runs, so closures
//! passed to [`with_handle`] / [`with_handle_mut`] may register, look up,
//! take and drop handles on any shard; the cell's own lock orders borrows of
//! the same payload across threads (see [`NativePayloadCell`] for the
//! same-thread rules).
//!
//! [`get_handle`] / [`get_handle_mut`] return `'static` references
//! into the boxed payload, which does not move while registered. The caller
//! must not drop the handle (via [`take_handle`] / [`drop_handle`]) while
//! such a reference is live: nothing tracks it. Multi-threaded wrappers
//! should use [`with_handle`], whose borrow a removal waits for.

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use crate::{
    NativeLeaseKind, NativePayloadCell, NativeRegistrationIdentity, NativeRegistrationKind,
    NativeRegistrationLease, NativeRegistrationRegistry, NativeRegistryDomain, PayloadRemoval,
};
use dashmap::DashMap;
use std::sync::LazyLock as Lazy;

/// Opaque integer handle to a Rust object. `0` is reserved as
/// [`INVALID_HANDLE`]; valid handles start at `1`.
pub type Handle = i64;

/// Sentinel value for "no handle" / null. Never returned by
/// [`register_handle`]; may be passed in by FFI callers when the
/// JS side has `null` / `undefined`.
pub const INVALID_HANDLE: Handle = 0;

/// Hashes a handle id for the payload maps. Ids are small sequential integers
/// chosen by the registry, never by a client, so a multiplicative mix spreads
/// them over shards and buckets without SipHash's per-probe cost.
#[derive(Default, Clone, Copy)]
pub struct HandleIdHasher(u64);

impl std::hash::Hasher for HandleIdHasher {
    #[inline]
    fn finish(&self) -> u64 {
        let mixed = self.0.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        mixed ^ (mixed >> 29)
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0.rotate_left(8)) ^ u64::from(byte);
        }
    }
    #[inline]
    fn write_i64(&mut self, id: i64) {
        self.0 = id as u64;
    }
    #[inline]
    fn write_u64(&mut self, id: u64) {
        self.0 = id;
    }
}

/// Build hasher for maps keyed by a [`Handle`].
pub type HandleIdBuildHasher = std::hash::BuildHasherDefault<HandleIdHasher>;

static HANDLES: Lazy<DashMap<Handle, Arc<NativePayloadCell>, HandleIdBuildHasher>> =
    Lazy::new(|| DashMap::with_hasher(HandleIdBuildHasher::default()));
static DEFERRED: crate::DeferredCells = crate::DeferredCells::new();
/// 1 is the `node:readline` interface of `process.stdin`.
const FFI_HANDLE_ID_START: Handle = 2;

// ---------------------------------------------------------------------------
// Per-type id index for rarely-instanced, frequently-enumerated types.
//
// `iter_handles_of` / `iter_handle_ids_of` used to walk EVERY entry of
// `HANDLES` and downcast each one. perry-ext-http's per-tick pump does that
// four times a tick (keepalive probe + one walk per server kind) just to find
// the one or two server handles, so its cost grew with every other live handle
// in the process — and since `req.socket` became a per-connection handle, a
// server holding N keep-alive connections paid O(N) per tick: -9% req/s at
// c=256 on the bench mini. A type declared through `index_handle_type::<T>()`
// keeps its live ids in a side list maintained by register/remove, and the
// three iterators visit only those ids.
//
// Cost for everything else: `register_handle` / removal compare the payload's
// `TypeId` against at most `MAX_INDEXED_TYPES` declared ids (none when nothing
// was declared). Only declare types with few live instances — the side list is
// a `Vec` updated by linear search on removal.
// ---------------------------------------------------------------------------

const MAX_INDEXED_TYPES: usize = 8;
static INDEXED_LEN: AtomicUsize = AtomicUsize::new(0);
static INDEXED_TYPES: [OnceLock<TypeId>; MAX_INDEXED_TYPES] =
    [const { OnceLock::new() }; MAX_INDEXED_TYPES];
static INDEXED_IDS: [Mutex<Vec<Handle>>; MAX_INDEXED_TYPES] =
    [const { Mutex::new(Vec::new()) }; MAX_INDEXED_TYPES];
static INDEX_DECLARE: Mutex<()> = Mutex::new(());

#[inline]
fn indexed_slot(type_id: TypeId) -> Option<usize> {
    let len = INDEXED_LEN.load(Ordering::Acquire);
    (0..len).find(|&slot| INDEXED_TYPES[slot].get() == Some(&type_id))
}

fn lock_index(slot: usize) -> std::sync::MutexGuard<'static, Vec<Handle>> {
    INDEXED_IDS[slot]
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The live ids of an indexed type, snapshotted so callers may register or
/// drop handles while visiting them. `None` when `T` is not indexed.
fn indexed_ids_of<T: 'static>() -> Option<Vec<Handle>> {
    let slot = indexed_slot(TypeId::of::<T>())?;
    Some(lock_index(slot).clone())
}

/// Keep a side list of the live handle ids whose payload is a `T`, so
/// [`iter_handles_of`], [`iter_handles_of_mut`] and [`iter_handle_ids_of`] for
/// `T` visit only those instead of walking the whole registry.
///
/// Idempotent, and correct at any time: handles of `T` registered before the
/// call are backfilled. Meant for types with few live instances that are
/// enumerated often (servers polled every event-loop tick). Declaring more
/// than `MAX_INDEXED_TYPES` types leaves the extras unindexed (they keep the
/// full walk), which is slower but never wrong.
pub fn index_handle_type<T: 'static + Send + Sync>() {
    let type_id = TypeId::of::<T>();
    if indexed_slot(type_id).is_some() {
        return;
    }
    let _declaring = INDEX_DECLARE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if indexed_slot(type_id).is_some() {
        return;
    }
    let slot = INDEXED_LEN.load(Ordering::Acquire);
    if slot >= MAX_INDEXED_TYPES {
        return;
    }
    // Hold the slot's list across publication and backfill: a concurrent
    // register/remove of `T` that sees the new length waits here until the
    // backfill is in, and one that raced ahead of publication is either found
    // by the walk (its insert happened first) or already gone from the map.
    let mut ids = lock_index(slot);
    let _ = INDEXED_TYPES[slot].set(type_id);
    INDEXED_LEN.store(slot + 1, Ordering::Release);
    for entry in HANDLES.iter() {
        if entry.value().is::<T>() {
            ids.push(*entry.key());
        }
    }
}

fn index_note_registered(type_id: TypeId, handle: Handle) {
    if let Some(slot) = indexed_slot(type_id) {
        let mut ids = lock_index(slot);
        // A registration racing `index_handle_type`'s backfill can already
        // be listed.
        if !ids.contains(&handle) {
            ids.push(handle);
        }
    }
}

fn index_note_removed(type_id: TypeId, handle: Handle) {
    if let Some(slot) = indexed_slot(type_id) {
        let mut ids = lock_index(slot);
        if let Some(position) = ids.iter().position(|&id| id == handle) {
            ids.swap_remove(position);
        }
    }
}
const FFI_HANDLE_ID_END: Handle = 0x40000;

const FREE_HANDLES_CAP: usize = 64 * 1024;
pub(crate) static REGISTRATIONS: Lazy<NativeRegistrationRegistry> = Lazy::new(|| {
    NativeRegistrationRegistry::new(FFI_HANDLE_ID_START, FFI_HANDLE_ID_END, FREE_HANDLES_CAP)
});

/// The process-wide numeric id pool behind every handle in the shared
/// `[1, 0x40000)` band. A private payload registry that mints ids in that band
/// must allocate them from this pool (under its own domain), or its ids alias
/// this map's and every "is this handle mine?" probe answers for the wrong
/// object (#11196: perry-stdlib's common registry minted its own `1` beside an
/// ext-net socket `1`). Clones name the same allocator.
pub fn shared_handle_id_pool() -> NativeRegistrationRegistry {
    REGISTRATIONS.clone()
}

/// The authoritative domain for payloads stored in this FFI map.
pub fn handle_registry_domain() -> NativeRegistryDomain {
    REGISTRATIONS.domain()
}

/// Lookup alone retains no lease; acquire rechecks the full identity.
pub fn handle_registration(handle: Handle) -> Option<NativeRegistrationIdentity> {
    REGISTRATIONS.identity(handle)
}

/// Acquire a counted reference only if this exact registration is still Live.
/// The lease orders id reuse; it does not retain the payload or a payload borrow.
pub fn acquire_handle_registration(
    identity: NativeRegistrationIdentity,
    kind: NativeLeaseKind,
) -> Option<NativeRegistrationLease> {
    REGISTRATIONS.acquire(identity, kind)
}

/// Advance both quarantine tiers. A retired id is reusable only after its
/// deadline/drain boundary and the release of every wrapper/operation lease.
pub fn drain_quarantined_handles() -> usize {
    REGISTRATIONS.drain(Instant::now())
}

static ROOT_SCANNERS: Lazy<Mutex<Vec<fn(&mut dyn FnMut(f64))>>> =
    Lazy::new(|| Mutex::new(Vec::new()));
static MUTABLE_ROOT_SCANNERS: Lazy<Mutex<Vec<NamedGcMutableRootScanner>>> =
    Lazy::new(|| Mutex::new(Vec::new()));

thread_local! {
    static ROOT_SCANNER_TRAMPOLINE_REGISTERED: Cell<bool> = const { Cell::new(false) };
    static MUTABLE_ROOT_SCANNER_TRAMPOLINES_REGISTERED: RefCell<Vec<usize>> = const {
        RefCell::new(Vec::new())
    };
}

type PerryFfiRootMarker = extern "C" fn(value: f64, ctx: *mut c_void);
type PerryFfiRootScanner = extern "C" fn(mark: PerryFfiRootMarker, ctx: *mut c_void);
type PerryFfiMutableRootVisitor =
    extern "C" fn(kind: u32, slot: *mut c_void, ctx: *mut c_void) -> bool;
type PerryFfiNamedMutableRootScanner =
    extern "C" fn(scanner_id: usize, visit: PerryFfiMutableRootVisitor, ctx: *mut c_void);

#[derive(Clone, Copy)]
struct NamedGcMutableRootScanner {
    scanner: GcMutableRootScanner,
}

const FFI_ROOT_SLOT_I64: u32 = 1;
const FFI_ROOT_SLOT_USIZE: u32 = 2;
const FFI_ROOT_SLOT_RAW_MUT_PTR: u32 = 3;
const FFI_ROOT_SLOT_NANBOX_F64: u32 = 4;
const FFI_ROOT_SLOT_NANBOX_U64: u32 = 5;

unsafe extern "C" {
    fn perry_ffi_gc_register_root_scanner(scanner: PerryFfiRootScanner);
    fn perry_ffi_gc_root_visitor_is_full_mark(ctx: *mut c_void) -> bool;
    fn perry_ffi_gc_register_mutable_root_scanner_named(
        source_ptr: *const u8,
        source_len: usize,
        scanner_id: usize,
        scanner: PerryFfiNamedMutableRootScanner,
    );
}

// perry-runtime hook: register a probe the runtime's generic method dispatcher
// consults to tell a `register_handle` id apart from a Node timer id (both
// occupy the pointer-tagged small-integer band). Defined in perry-runtime and
// resolved at the final link of any real Perry binary.
//
// The declaration is gated OUT of perry-ffi's own unit-test binary when
// `runtime-link` is off, where a no-op stub stands in instead (see below) —
// otherwise the always-present `extern` item and the stub would clash (E0428).
#[cfg(not(all(test, not(feature = "runtime-link"))))]
unsafe extern "C" {
    fn js_register_ffi_handle_exists_probe(probe: extern "C" fn(handle: i64) -> bool);
}

// perry-ffi's own unit-test binary does not link perry-runtime: `runtime-link`
// is off by default and CI runs `cargo test -p perry-ffi` per-package in
// isolation (no `--workspace` feature unification, see `.github/workflows/
// test.yml`). The handle-registry tests below exercise `register_handle`,
// which calls `js_register_ffi_handle_exists_probe` to wire up the runtime's
// handle-vs-timer disambiguation probe. Give that test binary a no-op
// definition so it links and the registry tests keep running. Gated on
// `not(feature = "runtime-link")` so it never collides with perry-runtime's
// real definition — which is present whenever runtime-link is on, or at a
// wrapper's final link against libperry_runtime.a, neither of which is a
// perry-ffi `test` build.
// Same reason: `register_handle`'s exhaustion path references the runtime's
// throw entry, which this unit-test binary does not link. No test here
// exhausts the process-wide band; if one ever does, it aborts loudly.
#[cfg(all(test, not(feature = "runtime-link")))]
#[unsafe(no_mangle)]
unsafe extern "C" fn js_throw_error_with_code(
    _msg_ptr: *const u8,
    _msg_len: usize,
    _code_ptr: *const u8,
    _code_len: usize,
    _kind: i32,
) -> ! {
    std::process::abort()
}

#[cfg(all(test, not(feature = "runtime-link")))]
#[unsafe(no_mangle)]
unsafe extern "C" fn js_register_ffi_handle_exists_probe(
    _probe: extern "C" fn(handle: i64) -> bool,
) {
}

/// Probe handed to perry-runtime: is `handle` a live entry in this registry?
/// Used to disambiguate a `POINTER_TAG | id` value that names both a live
/// handle and a live timer (e.g. HTTP/2 server handle 1 vs `setTimeout` id 1),
/// so the runtime routes `server.close()` to the handle rather than swallowing
/// it as `clearTimeout`. See `class_handles::ffi_handle_exists`.
extern "C" fn ffi_handle_exists_probe(handle: Handle) -> bool {
    HANDLES.contains_key(&handle)
}

/// Register [`ffi_handle_exists_probe`] with perry-runtime exactly once, the
/// first time any handle is created. Done lazily (rather than at an init entry
/// point perry-ffi doesn't own) so it is wired up before any handle value can
/// reach the runtime's generic dispatcher.
fn ensure_handle_exists_probe_registered() {
    use std::sync::Once;
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        js_register_ffi_handle_exists_probe(ffi_handle_exists_probe);
    });
}

/// Function pointer type for native wrappers that expose mutable GC root slots.
///
/// Register one with [`gc_register_mutable_root_scanner`]. The scanner should
/// walk wrapper-owned storage and call the relevant [`GcRootVisitor`] method for
/// each slot that may hold a Perry heap pointer.
pub type GcMutableRootScanner = for<'a> fn(&mut GcRootVisitor<'a>);

/// Visitor passed to mutable GC root scanners.
///
/// The visitor does not expose runtime internals. Each method forwards the
/// address of a wrapper-owned slot to Perry's runtime so the GC can mark the
/// current referent and, during copied-minor evacuation, rewrite the slot to a
/// forwarded address.
pub struct GcRootVisitor<'a> {
    visit: PerryFfiMutableRootVisitor,
    ctx: *mut c_void,
    _marker: PhantomData<&'a mut ()>,
}

impl<'a> GcRootVisitor<'a> {
    /// Whether this visitor is performing a full reachability mark.
    pub fn is_full_mark(&self) -> bool {
        unsafe { perry_ffi_gc_root_visitor_is_full_mark(self.ctx) }
    }

    #[inline]
    fn new(visit: PerryFfiMutableRootVisitor, ctx: *mut c_void) -> Self {
        Self {
            visit,
            ctx,
            _marker: PhantomData,
        }
    }

    /// Visit a raw heap pointer stored in an `i64` slot.
    ///
    /// Returns `true` when the runtime rewrote the slot to a forwarded address.
    pub fn visit_i64_slot(&mut self, slot: &mut i64) -> bool {
        (self.visit)(FFI_ROOT_SLOT_I64, slot as *mut i64 as *mut c_void, self.ctx)
    }

    /// Visit a raw heap pointer stored in a `usize` slot.
    ///
    /// Returns `true` when the runtime rewrote the slot to a forwarded address.
    pub fn visit_usize_slot(&mut self, slot: &mut usize) -> bool {
        (self.visit)(
            FFI_ROOT_SLOT_USIZE,
            slot as *mut usize as *mut c_void,
            self.ctx,
        )
    }

    /// Visit a raw mutable heap pointer slot.
    ///
    /// Returns `true` when the runtime rewrote the slot to a forwarded address.
    pub fn visit_raw_mut_ptr_slot<T>(&mut self, slot: &mut *mut T) -> bool {
        (self.visit)(
            FFI_ROOT_SLOT_RAW_MUT_PTR,
            slot as *mut *mut T as *mut c_void,
            self.ctx,
        )
    }

    /// Visit a raw const heap pointer slot.
    ///
    /// Native UI backends commonly unbox a closure once and retain its code
    /// pointer as `*const u8`. The collector treats const and mutable pointee
    /// types identically; it only needs the address of the mutable pointer
    /// *slot* so an evacuating collection can rewrite it.
    ///
    /// Returns `true` when the runtime rewrote the slot to a forwarded address.
    pub fn visit_raw_const_ptr_slot<T>(&mut self, slot: &mut *const T) -> bool {
        (self.visit)(
            FFI_ROOT_SLOT_RAW_MUT_PTR,
            slot as *mut *const T as *mut c_void,
            self.ctx,
        )
    }

    /// Visit a NaN-boxed JS value stored as an `f64`.
    ///
    /// Returns `true` when the runtime rewrote the slot to a forwarded address.
    pub fn visit_nanbox_f64_slot(&mut self, slot: &mut f64) -> bool {
        (self.visit)(
            FFI_ROOT_SLOT_NANBOX_F64,
            slot as *mut f64 as *mut c_void,
            self.ctx,
        )
    }

    /// Visit a NaN-boxed JS value stored as raw `u64` bits.
    ///
    /// Returns `true` when the runtime rewrote the slot to a forwarded address.
    pub fn visit_nanbox_u64_slot(&mut self, slot: &mut u64) -> bool {
        (self.visit)(
            FFI_ROOT_SLOT_NANBOX_U64,
            slot as *mut u64 as *mut c_void,
            self.ctx,
        )
    }
}

/// Register `value` under a fresh handle and return the handle.
///
/// `T` must be `Send + Sync + 'static` — the registry is shared
/// across threads (tokio workers may resolve promises that touch
/// handle data while the main thread is also touching it).
pub fn register_handle<T: 'static + Send + Sync>(value: T) -> Handle {
    crate::event_pump::ensure_handle_tick_hook_registered();
    ensure_handle_exists_probe_registered();
    crate::handle_lifecycle::note_registration();
    let identity = match REGISTRATIONS.begin_registration(NativeRegistrationKind::Payload) {
        Ok(identity) => identity,
        Err(error) => {
            drop(value);
            throw_handle_ids_exhausted(error)
        }
    };
    let handle = identity.numeric_id();
    // Pending blocks acquisition/reuse while the payload-map lock is held.
    let previous = HANDLES.insert(handle, NativePayloadCell::new(value));
    assert!(
        previous.is_none(),
        "pending native id must have an empty payload slot"
    );
    // Still pending, so the id cannot be reused before the index has it.
    index_note_registered(TypeId::of::<T>(), handle);
    assert!(REGISTRATIONS.publish(identity));
    handle
}

/// True exhaustion of the shared band — every id live, quarantined, or still
/// named by a reachable JS value — is a catchable `Error` with code
/// `ERR_PERRY_HANDLE_IDS_EXHAUSTED` rather than a process-aborting panic
/// (#11453). Steady-state churn cannot reach it: retired ids recycle through
/// the collector, and reclamation is requested first so a later registration
/// can succeed.
fn throw_handle_ids_exhausted(error: crate::NativeRegistrationError) -> ! {
    crate::handle_lifecycle::request_full_trace();
    let message = format!(
        "Perry native handle ids exhausted ({error:?}): all {} ids of the shared handle \
         band are live or still referenced",
        FFI_HANDLE_ID_END - FFI_HANDLE_ID_START
    );
    crate::throw_with_code(
        &message,
        "ERR_PERRY_HANDLE_IDS_EXHAUSTED",
        crate::ErrorKind::Error,
    )
}

/// Reserve from the shared numeric pool without inserting an FFI payload.
/// Exhaustion preserves the legacy zero sentinel.
pub fn reserve_handle_id() -> Handle {
    reserve_handle_id_in_domain(handle_registry_domain())
}

/// Reserve an id for a private payload registry using its authoritative domain.
/// The caller publishes no JavaScript value here and must populate its own map
/// before handing the numeric id to its clients.
pub fn reserve_handle_id_in_domain(domain: NativeRegistryDomain) -> Handle {
    crate::event_pump::ensure_handle_tick_hook_registered();
    crate::handle_lifecycle::note_registration();
    let Ok(identity) =
        REGISTRATIONS.begin_registration_in_domain(domain, NativeRegistrationKind::Reserved)
    else {
        return INVALID_HANDLE;
    };
    assert!(REGISTRATIONS.publish(identity));
    identity.numeric_id()
}

/// Retire a reserved id after its owner removed the payload. Duplicate frees,
/// zero, and attempts to free ordinary payload ids leave the queues unchanged.
pub fn free_handle_id(id: Handle) {
    free_reserved_id(id, None);
}

/// Retire a reserved id after its owner removes the payload, delaying reuse
/// until a later drain at or after `deadline` with both lease counts at zero.
/// Zero, duplicate retirement, and ordinary payload ids leave queues unchanged.
pub fn free_handle_id_until(id: Handle, deadline: Instant) {
    free_reserved_id(id, Some(deadline));
}

/// A reserved id reached JS through its owner's map, so it parks like a
/// payload id: reusable once a full trace proves no value names it.
fn free_reserved_id(id: Handle, deadline: Option<Instant>) {
    if let Some(identity) = REGISTRATIONS.begin_retirement(id, NativeRegistrationKind::Reserved) {
        park(identity, deadline);
    }
}

/// Every retirement in the shared band waits for the collector's proof
/// (`handle_lifecycle`): a JS value copies an id with no hook, so no tick
/// quarantine or lease can tell when the last copy died.
fn park(identity: crate::NativeRegistrationIdentity, deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => crate::handle_lifecycle::park_retired_until(identity, deadline),
        None => crate::handle_lifecycle::park_retired(identity),
    }
}

/// The cell registered under `handle`. The map's shard lock is released when
/// this returns, so no registry lock is held while caller code runs.
#[inline]
fn cell(handle: Handle) -> Option<Arc<NativePayloadCell>> {
    HANDLES.get(&handle).map(|entry| Arc::clone(entry.value()))
}

/// Look up a handle and run `f` against the borrowed value.
/// Recommended over [`get_handle`]: the borrow is scoped, so a concurrent
/// [`take_handle`] / [`drop_handle`] on another thread waits for it.
///
/// No registry lock is held while `f` runs, so `f` may register, look up,
/// take and drop handles.
///
/// Inside a closure of the same handle on this thread (at any nesting depth):
/// inside a `with_handle` closure this runs `f` (shared borrows nest); inside
/// a [`with_handle_mut`] closure it returns `None` without running `f`.
/// Also `None` when the handle is unknown, holds another type, or was removed.
pub fn with_handle<T: 'static + Send + Sync, R, F: FnOnce(&T) -> R>(
    handle: Handle,
    f: F,
) -> Option<R> {
    NativePayloadCell::with_entry(HANDLES.get(&handle)?, f)
}

/// Look up a handle and run `f` against a mutable borrow. No registry lock is
/// held while `f` runs. Another thread's borrow of the handle is waited for.
///
/// Inside a [`with_handle`] or `with_handle_mut` closure of the same handle on
/// this thread (at any nesting depth) this returns `None` without running
/// `f`: Rust cannot hand out `&mut` while that borrow is live. Also `None`
/// when the handle is unknown, holds another type, or was removed.
pub fn with_handle_mut<T: 'static + Send + Sync, R, F: FnOnce(&mut T) -> R>(
    handle: Handle,
    f: F,
) -> Option<R> {
    // A mutable borrow may store an edge into a parked payload.
    crate::handle_lifecycle::note_mutable_access(handle);
    NativePayloadCell::with_mut_entry(HANDLES.get(&handle)?, f)
}

/// Borrow the handle's value as `&'static T`. The reference is
/// only stable as long as the payload is registered: drop
/// or take it while a borrow is outstanding and you've got a
/// dangle (a removal inside a [`with_handle`] closure of the same handle
/// keeps the payload until that closure returns). Prefer [`with_handle`].
///
/// Inside a closure of the same handle on this thread it returns the pointer
/// without waiting; aliasing a live `&mut` is then the caller's to avoid.
pub fn get_handle<T: 'static + Send + Sync>(handle: Handle) -> Option<&'static T> {
    // SAFETY: the payload is boxed and does not move while registered; the
    // caller sequences removals against the returned reference.
    cell(handle)?.payload_ptr::<T>().map(|ptr| unsafe { &*ptr })
}

/// Mutable counterpart to [`get_handle`]: waits for other threads' borrows
/// while forming the pointer; inside a closure of the same handle on this
/// thread it returns the pointer without waiting (as [`get_handle`]).
pub fn get_handle_mut<T: 'static + Send + Sync>(handle: Handle) -> Option<&'static mut T> {
    crate::handle_lifecycle::note_mutable_access(handle);
    // SAFETY: as `get_handle`; exclusivity is the caller's contract.
    cell(handle)?
        .payload_ptr_mut::<T>()
        .map(|ptr| unsafe { &mut *ptr })
}

/// Remove the handle from the registry and return its value if
/// the type matches. After this, the handle is no longer valid.
///
/// Inside a [`with_handle`] / [`with_handle_mut`] closure of the same handle
/// on this thread (at any nesting depth) the value cannot be moved out: this
/// returns `None`, removes nothing and the handle stays registered. Another
/// thread's borrow is waited for.
pub fn take_handle<T: 'static + Send + Sync>(handle: Handle) -> Option<T> {
    if cell(handle).is_some_and(|cell| cell.borrowed_here()) {
        return None;
    }
    remove_payload(handle, None)
        .and_then(|boxed| boxed.downcast::<T>().ok())
        .map(|boxed| *boxed)
}

/// Remove the current payload; its native identity outlives retained leases.
/// Inside a closure borrowing the same handle on this thread, the handle is
/// removed at once (later lookups return `None`, this returns `true`) and the
/// payload is dropped when the outermost such closure returns. Another
/// thread's borrow is waited for.
pub fn drop_handle(handle: Handle) -> bool {
    retire_payload(handle, None)
}

/// Remove the current payload and return whether a payload was removed.
/// Its id is reused only after a full trace that began at or after `deadline`
/// proves no value names it; retained leases do not retain the removed payload.
/// Inside a closure of the same handle it behaves as [`drop_handle`] does.
pub fn drop_handle_until(handle: Handle, deadline: Instant) -> bool {
    retire_payload(handle, Some(deadline))
}

fn retire_payload(handle: Handle, deadline: Option<Instant>) -> bool {
    let Some(identity) = REGISTRATIONS.begin_retirement(handle, NativeRegistrationKind::Payload)
    else {
        return false;
    };
    let removal = unpublish(handle);
    park(identity, deadline);
    match removal {
        Some(PayloadRemoval::Taken(payload)) => {
            drop(payload);
            true
        }
        Some(PayloadRemoval::Deferred) => true,
        Some(PayloadRemoval::Gone) | None => false,
    }
}

fn remove_payload(handle: Handle, deadline: Option<Instant>) -> Option<Box<dyn Any + Send + Sync>> {
    let identity = REGISTRATIONS.begin_retirement(handle, NativeRegistrationKind::Payload)?;
    let removal = unpublish(handle);
    park(identity, deadline);
    match removal {
        Some(PayloadRemoval::Taken(payload)) => Some(payload),
        _ => None,
    }
}

/// Take `handle`'s cell out of the map and its payload out of the cell. The
/// id is retiring, so it cannot be reused before the index drops it. Neither
/// this nor the payload's destructor runs under a registry lock.
fn unpublish(handle: Handle) -> Option<PayloadRemoval> {
    let (_, cell) = HANDLES.remove(&handle)?;
    index_note_removed(cell.payload_type_id(), handle);
    Some(cell.remove(handle, &DEFERRED))
}

/// Park a registered payload whose owners are JS values once native code is
/// finished with it: `owner` drops it (through [`release_reclaimed_payload`]),
/// and its id is reissued, once a full trace proves no traced word names it.
/// Until then it stays registered and readable. Returns false when `handle`
/// is not a live registration.
pub fn park_reclaimable_ffi(
    handle: Handle,
    owner: &'static dyn crate::handle_lifecycle::ParkedPayloadOwner,
) -> bool {
    let Some(identity) = REGISTRATIONS.identity(handle) else {
        return false;
    };
    if !HANDLES.contains_key(&handle) {
        return false;
    }
    crate::handle_lifecycle::park_reclaimable(identity, owner);
    true
}

/// The release half of [`park_reclaimable_ffi`], for a
/// [`ParkedPayloadOwner::release`](crate::handle_lifecycle::ParkedPayloadOwner::release):
/// remove the payload of `identity` and hand the id back at once (the trace
/// already proved nothing names it; an outstanding lease still defers reuse).
/// `None` when a concurrent `drop_handle` retired it first, or when this
/// thread is inside a closure borrowing it (the payload is then dropped when
/// that closure returns). The caller drops the payload outside every registry
/// lock.
pub fn release_reclaimed_payload(
    identity: crate::NativeRegistrationIdentity,
) -> Option<Box<dyn Any + Send + Sync>> {
    if !REGISTRATIONS.begin_retirement_of(identity) {
        return None;
    }
    let removal = unpublish(identity.numeric_id());
    assert!(REGISTRATIONS.finish_retirement_reusable(identity));
    match removal {
        Some(PayloadRemoval::Taken(payload)) => Some(payload),
        _ => None,
    }
}

/// True if the handle currently maps to a registered object.
pub fn handle_exists(handle: Handle) -> bool {
    HANDLES.contains_key(&handle)
}

/// The registered and deferred cells whose payload is a `T`, with their ids,
/// collected so no shard lock is held while the caller visits them.
fn cells_of<T: 'static>() -> Vec<(Handle, Arc<NativePayloadCell>)> {
    let mut cells: Vec<_> = match indexed_ids_of::<T>() {
        Some(ids) => ids
            .into_iter()
            .filter_map(|id| {
                cell(id)
                    .filter(|cell| cell.is::<T>())
                    .map(|cell| (id, cell))
            })
            .collect(),
        None => HANDLES
            .iter()
            .filter(|entry| entry.value().is::<T>())
            .map(|entry| (*entry.key(), Arc::clone(entry.value())))
            .collect(),
    };
    cells.extend(
        DEFERRED
            .snapshot()
            .into_iter()
            .filter(|(_, cell)| cell.is::<T>()),
    );
    cells
}

/// Visit every registered handle whose stored type matches `T`,
/// invoking `f(&value)` for each.
///
/// Used by GC root scanners that need to keep user closures alive
/// — e.g. listener closures stored inside a registered handle's
/// payload. Without this, a malloc-triggered GC between
/// `.on(...)` and the dispatch would sweep the closure
/// (issue #35 pattern in perry-stdlib).
///
/// No registry lock is held while `f` runs. A payload this thread borrows
/// shared is visited; one it borrows mutably aborts the process (a scan
/// inside that closure would alias its `&mut`; see
/// [`NativePayloadCell::scan_mut`]).
///
/// Pair with [`gc_register_root_scanner`] to wire the scanner into
/// perry's GC.
pub fn iter_handles_of<T, F>(mut f: F)
where
    T: 'static + Send + Sync,
    F: FnMut(&T),
{
    for (_, cell) in cells_of::<T>() {
        cell.scan(&mut f);
    }
}

/// Visit every registered handle whose stored type matches `T`,
/// invoking `f(&mut value)` for each.
///
/// This is the mutable counterpart to [`iter_handles_of`]. It is intended for
/// mutable GC scanners that need to hand owned fields to
/// [`GcRootVisitor`], allowing copied-minor GC to rewrite those fields after
/// evacuation. Each payload is locked only while `f` visits it, so `f` may
/// register or remove handles. Other threads' borrows are waited for; a
/// payload this thread is borrowing at all aborts the process (see
/// [`NativePayloadCell::scan_mut`]).
pub fn iter_handles_of_mut<T, F>(mut f: F)
where
    T: 'static + Send + Sync,
    F: FnMut(&mut T),
{
    for (_, cell) in cells_of::<T>() {
        cell.scan_mut(&mut f);
    }
}

/// [`iter_handles_of_mut`] that also hands `f` the payload's id, for scanners
/// whose rule depends on the id's parked state
/// ([`crate::handle_lifecycle::payload_edges_are_rooted`]).
pub fn iter_handle_entries_of_mut<T, F>(mut f: F)
where
    T: 'static + Send + Sync,
    F: FnMut(Handle, &mut T),
{
    for (id, cell) in cells_of::<T>() {
        cell.scan_mut(|value| f(id, value));
    }
}

/// Visit every registered handle id whose stored type matches `T`,
/// invoking `f(handle_id)` for each.
///
/// Unlike [`iter_handles_of`], this hands the caller the integer
/// handle id rather than a borrow. Useful when the callback needs
/// to perform operations that can't be expressed against `&T`
/// (e.g. methods on `T` that need `&mut T`, or sites that must
/// drop / re-register the handle). The ids are collected first, so `f` may
/// do anything with the registry.
///
/// perry-ext-http's main-thread pump walks every registered
/// HttpServer / HttpsServer / Http2SecureServer handle each tick to
/// drain pending requests.
pub fn iter_handle_ids_of<T, F>(mut f: F)
where
    T: 'static + Send + Sync,
    F: FnMut(Handle),
{
    let ids: Vec<Handle> = match indexed_ids_of::<T>() {
        Some(ids) => ids
            .into_iter()
            .filter(|id| HANDLES.get(id).is_some_and(|entry| entry.value().is::<T>()))
            .collect(),
        None => HANDLES
            .iter()
            .filter(|entry| entry.value().is::<T>())
            .map(|entry| *entry.key())
            .collect(),
    };
    for id in ids {
        f(id);
    }
}

/// Register a legacy copy-only GC root scanner with Perry's runtime.
///
/// The scanner is called during every GC mark phase; it should call its `mark`
/// callback with each NaN-boxed JsValue that should be kept alive. This API
/// exposes copied values only. The runtime cannot rewrite wrapper-owned storage
/// discovered through this API, so registering any scanner here makes
/// low-pause copied-minor GC ineligible. It remains supported for legacy
/// fallback/full collection only. Prefer [`gc_register_mutable_root_scanner`]
/// for new scanners and for low-pause compatibility.
///
/// This registers through `perry_ffi_gc_register_root_scanner`, the stable
/// C ABI bridge exported by the runtime.
/// Wrapper authors typically combine this with [`iter_handles_of`]:
///
/// ```ignore
/// use perry_ffi::{gc_register_root_scanner, iter_handles_of, nanbox_string_bits};
///
/// fn scan_my_roots(mark: &mut dyn FnMut(f64)) {
///     iter_handles_of::<MyHandle, _>(|h| {
///         for closure_ptr in &h.callbacks {
///             // POINTER_TAG over the closure pointer.
///             let nanboxed = f64::from_bits(0x7FFD_0000_0000_0000 | (*closure_ptr as u64 & 0x0000_FFFF_FFFF_FFFF));
///             mark(nanboxed);
///         }
///     });
/// }
///
/// // Register once on first wrapper-method invocation.
/// gc_register_root_scanner(scan_my_roots);
/// ```
#[deprecated(
    note = "copy-only GC root scanners force fallback/full collection; use gc_register_mutable_root_scanner for low-pause GC"
)]
pub fn gc_register_root_scanner(scanner: fn(&mut dyn FnMut(f64))) {
    {
        let mut scanners = ROOT_SCANNERS
            .lock()
            .expect("perry-ffi root scanner registry poisoned");
        if !scanners
            .iter()
            .any(|registered| *registered as usize == scanner as usize)
        {
            scanners.push(scanner);
        }
    }
    ROOT_SCANNER_TRAMPOLINE_REGISTERED.with(|registered| {
        if !registered.get() {
            unsafe {
                perry_ffi_gc_register_root_scanner(scan_registered_roots);
            }
            registered.set(true);
        }
    });
}

/// Register an anonymous mutable GC root scanner with Perry's runtime.
///
/// This mutable scanner family is preferred for native wrappers that keep Perry
/// heap pointers in handle-owned Rust fields. Unlike
/// [`gc_register_root_scanner`], it exposes the actual slots, so copied-minor GC
/// can rewrite them after moving young objects. Prefer
/// [`gc_register_mutable_root_scanner_named`] for in-tree or package-owned
/// scanners so GC diagnostics can attribute roots to the wrapper that owns them.
///
/// Wrapper authors typically combine this with [`iter_handles_of_mut`]:
///
/// ```ignore
/// use perry_ffi::{gc_register_mutable_root_scanner_named, iter_handles_of_mut, GcRootVisitor};
///
/// fn scan_my_roots(visitor: &mut GcRootVisitor<'_>) {
///     iter_handles_of_mut::<MyHandle, _>(|h| {
///         visitor.visit_i64_slot(&mut h.callback);
///     });
/// }
///
/// gc_register_mutable_root_scanner_named("my-wrapper", scan_my_roots);
/// ```
pub fn gc_register_mutable_root_scanner(scanner: GcMutableRootScanner) {
    gc_register_mutable_root_scanner_named("ffi:anonymous", scanner);
}

/// Register a source-attributed mutable GC root scanner with Perry's runtime.
///
/// `source` should be a short, stable package or subsystem name such as
/// `perry-ext-http`. It is copied into runtime GC diagnostics and
/// verifier errors so native roots do not collapse behind `perry-ffi`'s shared
/// dispatcher.
pub fn gc_register_mutable_root_scanner_named(source: &'static str, scanner: GcMutableRootScanner) {
    assert_valid_root_source(source);
    let scanner_id = {
        let mut scanners = MUTABLE_ROOT_SCANNERS
            .lock()
            .expect("perry-ffi mutable root scanner registry poisoned");
        if let Some((scanner_id, _)) = scanners
            .iter()
            .enumerate()
            .find(|(_, registered)| registered.scanner as usize == scanner as usize)
        {
            scanner_id
        } else {
            let scanner_id = scanners.len();
            scanners.push(NamedGcMutableRootScanner { scanner });
            scanner_id
        }
    };
    MUTABLE_ROOT_SCANNER_TRAMPOLINES_REGISTERED.with(|registered| {
        let mut registered = registered.borrow_mut();
        if registered.contains(&scanner_id) {
            return;
        }
        unsafe {
            perry_ffi_gc_register_mutable_root_scanner_named(
                source.as_ptr(),
                source.len(),
                scanner_id,
                scan_registered_mutable_root_by_id,
            );
        }
        registered.push(scanner_id);
    });
}

/// A GC root scanner that registers itself without the shared scanner registry.
#[doc(hidden)]
pub trait StandaloneRootScanner {
    const SOURCE: &'static str;
    fn scan(visitor: &mut GcRootVisitor<'_>);
}

/// Registers `S` with the runtime directly. Every item it reaches is generic or `#[inline]`, so
/// the calling crate instantiates it and links nothing from this crate's archive member, which
/// also holds the async bridge and so names perry-stdlib symbols.
#[doc(hidden)]
#[inline]
pub fn gc_register_standalone_mutable_root_scanner<S: StandaloneRootScanner>() {
    extern "C" fn scan<S: StandaloneRootScanner>(
        _id: usize,
        visit: PerryFfiMutableRootVisitor,
        ctx: *mut c_void,
    ) {
        S::scan(&mut GcRootVisitor::new(visit, ctx));
    }
    assert_valid_root_source(S::SOURCE);
    // SAFETY: the runtime stores the trampoline and calls it with the visitor it supplies.
    unsafe {
        perry_ffi_gc_register_mutable_root_scanner_named(
            S::SOURCE.as_ptr(),
            S::SOURCE.len(),
            0,
            scan::<S>,
        );
    }
}

#[inline]
fn assert_valid_root_source(source: &'static str) {
    assert!(
        !source.is_empty() && source.len() <= 128 && source.chars().all(|c| !c.is_control()),
        "perry-ffi GC root scanner source must be non-empty, <= 128 bytes, and printable"
    );
}

extern "C" fn scan_registered_roots(mark: PerryFfiRootMarker, ctx: *mut c_void) {
    let scanners = ROOT_SCANNERS
        .lock()
        .expect("perry-ffi root scanner registry poisoned")
        .clone();
    for scanner in scanners {
        scanner(&mut |value| mark(value, ctx));
    }
}

extern "C" fn scan_registered_mutable_root_by_id(
    scanner_id: usize,
    visit: PerryFfiMutableRootVisitor,
    ctx: *mut c_void,
) {
    let scanner = MUTABLE_ROOT_SCANNERS
        .lock()
        .expect("perry-ffi mutable root scanner registry poisoned")
        .get(scanner_id)
        .copied();
    let Some(scanner) = scanner else {
        return;
    };
    let mut visitor = GcRootVisitor::new(visit, ctx);
    (scanner.scanner)(&mut visitor);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    extern "C" fn rewrite_const_pointer_slot(
        kind: u32,
        slot: *mut c_void,
        ctx: *mut c_void,
    ) -> bool {
        assert_eq!(kind, FFI_ROOT_SLOT_RAW_MUT_PTR);
        unsafe {
            *(slot as *mut *const u8) = ctx as *const u8;
        }
        true
    }

    #[test]
    fn const_pointer_root_slot_is_rewritten() {
        let original = 1_u8;
        let replacement = 2_u8;
        let mut slot = &original as *const u8;
        let mut visitor = GcRootVisitor::new(
            rewrite_const_pointer_slot,
            &replacement as *const u8 as *mut c_void,
        );

        assert!(visitor.visit_raw_const_ptr_slot(&mut slot));
        assert_eq!(slot, &replacement as *const u8);
    }

    #[test]
    fn round_trip_simple_value() {
        let _serial = recycle_serial();
        let h = register_handle(42_i64);
        assert_ne!(h, INVALID_HANDLE);
        assert!(h < FFI_HANDLE_ID_END);
        let v = with_handle::<i64, _, _>(h, |v| *v).expect("present");
        assert_eq!(v, 42);
        assert!(drop_handle(h));
        assert!(!handle_exists(h));
    }

    #[test]
    fn mutable_access_persists() {
        let _serial = recycle_serial();
        struct Counter(u32);
        let h = register_handle(Counter(0));
        with_handle_mut::<Counter, _, _>(h, |c| c.0 += 1).expect("present");
        with_handle_mut::<Counter, _, _>(h, |c| c.0 += 1).expect("present");
        let n = with_handle::<Counter, _, _>(h, |c| c.0).expect("present");
        assert_eq!(n, 2);
        drop_handle(h);
    }

    #[test]
    fn iter_handles_of_mut_updates_matching_values() {
        let _serial = recycle_serial();
        struct Counter(u32);
        let a = register_handle(Counter(1));
        let b = register_handle(Counter(10));
        let other = register_handle("not a counter".to_string());

        iter_handles_of_mut::<Counter, _>(|c| c.0 += 1);

        let mut values = Vec::new();
        iter_handles_of::<Counter, _>(|c| values.push(c.0));
        values.sort_unstable();
        assert_eq!(values, vec![2, 11]);

        drop_handle(a);
        drop_handle(b);
        drop_handle(other);
    }

    #[test]
    fn indexed_type_iterates_only_its_live_ids_including_backfill() {
        let _serial = recycle_serial();
        struct Indexed(u32);
        // Registered before the declaration: must be backfilled.
        let early = register_handle(Indexed(1));
        let noise: Vec<Handle> = (0..64).map(|i| register_handle(i as u64)).collect();
        index_handle_type::<Indexed>();
        index_handle_type::<Indexed>(); // idempotent: no duplicate slot/ids
        let late = register_handle(Indexed(2));

        let slot = indexed_slot(TypeId::of::<Indexed>()).expect("declared type is indexed");
        let mut listed = lock_index(slot).clone();
        listed.sort_unstable();
        let mut want = vec![early, late];
        want.sort_unstable();
        assert_eq!(listed, want, "the side list holds exactly the live ids");

        iter_handles_of_mut::<Indexed, _>(|v| v.0 += 10);
        let mut values = Vec::new();
        iter_handles_of::<Indexed, _>(|v| values.push(v.0));
        values.sort_unstable();
        assert_eq!(values, vec![11, 12]);
        let mut ids = Vec::new();
        iter_handle_ids_of::<Indexed, _>(|id| ids.push(id));
        ids.sort_unstable();
        assert_eq!(ids, want);

        // Removal (drop and take) leaves the side list.
        drop_handle(early);
        assert_eq!(take_handle::<Indexed>(late).map(|v| v.0), Some(12));
        assert!(lock_index(slot).is_empty());
        let mut after = 0;
        iter_handles_of::<Indexed, _>(|_| after += 1);
        assert_eq!(after, 0);

        // Other types are neither listed nor affected.
        assert!(indexed_slot(TypeId::of::<u64>()).is_none());
        let mut n = 0;
        iter_handles_of::<u64, _>(|_| n += 1);
        assert!(n >= noise.len());
        for h in noise {
            drop_handle(h);
        }
    }

    #[test]
    fn type_mismatch_returns_none() {
        let _serial = recycle_serial();
        let h = register_handle(42_i64);
        // Same handle, wrong type — no value comes back.
        let r = with_handle::<String, _, _>(h, |s| s.clone());
        assert!(r.is_none());
        drop_handle(h);
    }

    #[test]
    fn handles_are_unique() {
        let _serial = recycle_serial();
        let a = register_handle(1_i32);
        let b = register_handle(2_i32);
        assert_ne!(a, b);
        drop_handle(a);
        drop_handle(b);
    }

    // ----------------------------------------------------------------
    // Id-recycling freelist.
    //
    // The registry is process-wide and the default test harness runs
    // these in parallel, so the reuse-sensitive tests below serialize on
    // `RECYCLE_TEST_LOCK` and assert the *recycling contract* (a freed id
    // is reused, fresh-id consumption stays bounded) rather than a fixed id
    // value, while excluding other registry fixtures from the interval. It
    // still fails against a no-reclaim `drop_handle` (the freed id never
    // lands on the freelist, so it is never reused and id consumption is
    // unbounded). The bounding invariant is tested in isolation against a
    // local native registry with a small queue capacity.
    // ----------------------------------------------------------------

    // Every fixture that drains or observes post-removal ids shares this lock,
    // including the sibling registration_tests module and its worker lifetime.
    pub(super) static RECYCLE_TEST_LOCK: Mutex<()> = Mutex::new(());

    /// Recycling tests run one at a time, each on a thread that owns a heap
    /// (with the runtime linked), so the ids it retires are its own to decide.
    pub(super) fn recycle_serial() -> std::sync::MutexGuard<'static, ()> {
        let serial = RECYCLE_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        #[cfg(feature = "runtime-link")]
        perry_runtime::gc::gc_init();
        serial
    }

    /// One tick drain, then two full traces in which no word names any id:
    /// the first ages every parked id past its young epoch, the second
    /// releases it. Ids are reissued only through that proof.
    pub(super) fn collect_unobserved() {
        drain_quarantined_handles();
        for _ in 0..2 {
            crate::handle_lifecycle::trace_phase_for_tests(0);
            crate::handle_lifecycle::trace_phase_for_tests(1);
        }
    }

    /// One full trace whose heap holds `held` as `HANDLE_TAG` words.
    fn trace_observing(held: &[Handle]) {
        crate::handle_lifecycle::trace_phase_for_tests(0);
        for &id in held {
            assert!(crate::handle_lifecycle::observe_for_tests(boxed(id)));
        }
        crate::handle_lifecycle::trace_phase_for_tests(1);
    }

    pub(super) fn boxed(id: Handle) -> u64 {
        0xFFF9_0000_0000_0000 | id as u64
    }

    /// Whether `id` could be registered again right now (registers and retires
    /// it reusably when it can, leaving the pool as it found it).
    pub(super) fn reissuable(id: Handle) -> bool {
        let Ok(identity) =
            REGISTRATIONS.begin_registration_with_id(id, NativeRegistrationKind::Payload)
        else {
            return false;
        };
        assert!(REGISTRATIONS.publish(identity));
        assert!(REGISTRATIONS.begin_retirement_of(identity));
        assert!(REGISTRATIONS.finish_retirement_reusable(identity));
        true
    }

    #[test]
    fn a_dropped_id_is_not_reissued_by_tick_drains() {
        let _serial = recycle_serial();
        let h = register_handle(1_u8);
        assert!(drop_handle(h));
        for _ in 0..5 {
            drain_quarantined_handles();
        }
        assert!(!reissuable(h), "a tick drain must not recycle a retired id");
        collect_unobserved();
        assert!(reissuable(h), "two traces naming nothing release the id");
    }

    #[test]
    fn young_survivors_do_not_raise_the_trace_trigger() {
        use crate::handle_lifecycle::{trace_trigger_for_tests, MIN_TRIGGER};
        let _serial = recycle_serial();
        collect_unobserved();
        let ids: Vec<Handle> = (0..3 * MIN_TRIGGER)
            .map(|i| {
                let h = register_handle(i as u32);
                assert!(drop_handle(h));
                h
            })
            .collect();
        // One trace keeps every id as young: they say nothing about what the
        // program holds, so the trigger must not grow on them.
        trace_observing(&[]);
        assert!(ids.iter().all(|&h| !reissuable(h)));
        assert_eq!(trace_trigger_for_tests(), (MIN_TRIGGER, 0));
        // The next trace decides them: the ids a word names are the live
        // ones, and the trigger is twice those, never below the floor.
        let held = &ids[..MIN_TRIGGER];
        trace_observing(held);
        assert_eq!(trace_trigger_for_tests(), (2 * MIN_TRIGGER, MIN_TRIGGER));
        assert!(ids[MIN_TRIGGER..].iter().all(|&h| reissuable(h)));
        collect_unobserved();
        assert_eq!(trace_trigger_for_tests(), (MIN_TRIGGER, 0));
    }

    #[test]
    fn an_id_named_by_a_traced_word_is_never_reissued() {
        let _serial = recycle_serial();
        let h = register_handle(2_u8);
        assert!(drop_handle(h));
        for _ in 0..4 {
            trace_observing(&[h]);
            assert!(!reissuable(h), "a JS value still holds the id");
        }
        collect_unobserved();
        assert!(reissuable(h));
    }

    #[test]
    fn weak_key_verdict_agrees_with_the_release() {
        let _serial = recycle_serial();
        let h = register_handle(3_u8);
        assert!(drop_handle(h));
        crate::handle_lifecycle::trace_phase_for_tests(0);
        assert!(
            crate::handle_lifecycle::is_live_for_tests(boxed(h)),
            "a young parked id keeps its weak entries"
        );
        crate::handle_lifecycle::trace_phase_for_tests(1);
        assert!(!reissuable(h));
        crate::handle_lifecycle::trace_phase_for_tests(0);
        assert!(!crate::handle_lifecycle::is_live_for_tests(boxed(h)));
        crate::handle_lifecycle::trace_phase_for_tests(1);
        assert!(
            reissuable(h),
            "the trace that deleted its weak entries releases it"
        );
        assert!(crate::handle_lifecycle::is_live_for_tests(boxed(h)));
    }

    #[test]
    fn a_weak_key_named_by_a_traced_word_stays_live() {
        let _serial = recycle_serial();
        let h = register_handle(4_u8);
        assert!(drop_handle(h));
        collect_unobserved();
        let h = register_handle(5_u8);
        assert!(drop_handle(h));
        trace_observing(&[]);
        crate::handle_lifecycle::trace_phase_for_tests(0);
        assert!(!crate::handle_lifecycle::is_live_for_tests(boxed(h)));
        assert!(crate::handle_lifecycle::observe_for_tests(boxed(h)));
        assert!(crate::handle_lifecycle::is_live_for_tests(boxed(h)));
        crate::handle_lifecycle::trace_phase_for_tests(1);
        assert!(!reissuable(h));
        collect_unobserved();
        assert!(reissuable(h));
    }

    #[test]
    fn a_grace_deadline_outlives_unobserved_traces() {
        let _serial = recycle_serial();
        let h = register_handle(6_u8);
        assert!(drop_handle_until(
            h,
            Instant::now() + Duration::from_secs(3600)
        ));
        collect_unobserved();
        crate::handle_lifecycle::trace_phase_for_tests(0);
        assert!(crate::handle_lifecycle::is_live_for_tests(boxed(h)));
        crate::handle_lifecycle::trace_phase_for_tests(1);
        assert!(!reissuable(h));
        let r = reserve_handle_id();
        free_handle_id_until(r, Instant::now() - Duration::from_secs(1));
        collect_unobserved();
        assert!(reissuable(r), "an elapsed deadline adds no hold");
    }

    /// Register `value`, reporting whether `register_handle` REUSED a parked
    /// id rather than minting a fresh one (the recycling contract). A pop
    /// leaves the fresh-id counter untouched; a fresh mint advances it, which a
    /// no-reclaim build would do on every register. Returns `(handle, reused)`.
    fn register_observing_reuse<T: 'static + Send + Sync>(value: T) -> (Handle, bool) {
        let before = REGISTRATIONS.next_fresh_id_for_tests();
        let handle = register_handle(value);
        let reused = REGISTRATIONS.next_fresh_id_for_tests() == before;
        (handle, reused)
    }

    /// Free `id`, then register `value` and keep retrying until we observe a
    /// REUSE (the new registration drew a parked id instead of minting fresh),
    /// returning the reused handle. Each non-reusing attempt is dropped so it
    /// re-parks an id for the next try.
    ///
    /// A freed id now sits in QUARANTINE until [`drain_quarantined_handles`]
    /// promotes it to the freelist (the ABA fix), so each attempt drains first
    /// — exactly what the host event loop does once per tick. A no-reclaim
    /// `drop_handle` would quarantine NOTHING, so the drain promotes nothing
    /// and reuse never happens: the contract still fails hard against a build
    /// that doesn't reclaim.
    ///
    /// The bounded retry is what makes the reuse assertion both robust and
    /// meaningful on the process-wide freelist. All registry fixtures in this
    /// binary now share RECYCLE_TEST_LOCK, so no other fixture may drain or
    /// consume a row during this interval. The existing bounded retry still
    /// distinguishes reuse from a removal path that never queues any ids.
    fn drop_then_register_reusing<T: 'static + Send + Sync>(id: Handle, value: T) -> Handle
    where
        T: Clone,
    {
        assert!(drop_handle(id), "the id to recycle must have been live");
        for _ in 0..10_000 {
            // Promote prior-tick quarantined ids to the freelist (the host
            // pump's per-tick drain), then observe whether register reuses one.
            collect_unobserved();
            let (handle, reused) = register_observing_reuse(value.clone());
            if reused {
                return handle;
            }
            // This attempt minted fresh; retire it before checking reuse again.
            assert!(drop_handle(handle));
        }
        panic!(
            "register_handle never reused a freed id across 10000 attempts — \
             ids are not being recycled (a no-reclaim drop_handle would do this)"
        );
    }

    #[test]
    fn register_drop_register_reuses_a_freed_id() {
        // End-to-end: a register/drop/register cycle reuses the freed id rather
        // than minting a second fresh one. A no-reclaim `drop_handle` parks
        // nothing, so `register_handle` would always mint fresh and
        // `drop_then_register_reusing` would never observe reuse — a hard fail.
        let _serial = recycle_serial();

        let h1 = register_handle(7_i64);
        let h2 = drop_then_register_reusing(h1, 9_i64);
        assert_eq!(with_handle::<i64, _, _>(h2, |v| *v), Some(9));
        assert!(drop_handle(h2));
    }

    #[test]
    fn reused_id_carries_no_stale_state() {
        let _serial = recycle_serial();

        // Register a String, drop it, then register a different type under the
        // RECYCLED id. The recycled id must resolve to the NEW value with the
        // NEW type — never the prior String (cross-request bleed). The String
        // is no longer reachable because its entry was removed at drop.
        //
        // `drop_then_register_reusing` guarantees the second register actually
        // reused the freed id, so this test exercises the recycle path — it
        // would never silently pass on a no-reclaim registry where the
        // stale-state question is moot.
        let first = register_handle("stale".to_string());
        let second = drop_then_register_reusing(first, 1234_i64);
        assert!(
            with_handle::<String, _, _>(second, |s| s.clone()).is_none(),
            "recycled id must not expose the prior handle's value or type"
        );
        assert_eq!(with_handle::<i64, _, _>(second, |v| *v), Some(1234));
        drop_handle(second);
    }

    #[test]
    fn freed_id_is_not_reusable_until_drained_no_cross_request_bleed() {
        // The ABA / use-after-recycle regression. Models the HTTP cross-request
        // body bleed in handle-registry terms (the layer where the hazard lives,
        // independent of perry-ext-http's reaper plumbing): a response R1
        // is registered under id `h`; the handler returns before `res.end()` and
        // the request is later finalized, freeing `h`; within the SAME tick a new
        // request registers its response R2; then a stale `res.write`/`res.end`
        // from the retired handler fires, carrying only the bare id `h`, and
        // mutates whatever `h` resolves to.
        //
        // The hazard: if the free made `h` immediately reusable, the new
        // registration would re-occupy `h` with R2 and the stale write would
        // mutate R2 — one request's body bleeding into another's. The quarantine
        // makes a freed id reusable only after `drain_quarantined_handles` (the
        // host pump's per-tick promotion, which runs only AFTER the finalizing
        // handler's microtasks — and thus any stale writes — have drained). So
        // within the tick `h` resolves to NOTHING, and the stale write no-ops
        // against the empty slot exactly as it did before the freelist existed.
        let _serial = recycle_serial();

        // A `ServerResponse`-shaped stand-in: the field a bleed would corrupt.
        #[derive(Clone)]
        struct Response {
            buffered_body: Vec<u8>,
        }

        // Register R1, capturing its id (the stale `res` holds this).
        let h = register_handle(Response {
            buffered_body: b"request-1-body".to_vec(),
        });

        // Finalize R1 — it is removed from the registry and its id freed
        // (quarantined, NOT yet on the freelist).
        assert!(drop_handle(h));

        // A new request registers R2 in the SAME tick (no drain yet). Because
        // `h` is quarantined, register_handle CANNOT hand `h` back — R2 gets a
        // different id. This is the load-bearing assertion: revert the
        // quarantine (recycle straight to the freelist) and `h2 == h`, so the
        // stale write below lands on R2 and the final assertion fails.
        let h2 = register_handle(Response {
            buffered_body: b"request-2-body".to_vec(),
        });
        assert_ne!(
            h2, h,
            "a just-freed id must not be reusable within the same tick — \
             reusing it lets a stale handle holder corrupt the new request"
        );

        // The stale write fires against `h`. With the quarantine, `h` resolves
        // to nothing — a safe no-op (mirrors how the HTTP FFI's
        // `get_handle::<ServerResponse>(h)` returns None → early-return).
        let appended = with_handle_mut::<Response, _, _>(h, |r| {
            r.buffered_body.extend_from_slice(b"-STALE-WRITE");
        });
        assert!(
            appended.is_none(),
            "a stale write to a finalized (quarantined) id must hit an empty \
             slot, not a live object"
        );

        // R2's body is pristine — the stale write did NOT bleed into it.
        let r2_body = with_handle::<Response, _, _>(h2, |r| r.buffered_body.clone())
            .expect("R2 is still live");
        assert_eq!(
            r2_body, b"request-2-body",
            "the second request's response body must be untouched by the \
             stale write to the finalized first request's id"
        );

        // After a tick boundary (drain), `h` is safely reusable again — and a
        // fresh registration under it carries no stale R1 state.
        collect_unobserved();
        let h3 = drop_then_register_reusing(
            h2,
            Response {
                buffered_body: b"request-3-body".to_vec(),
            },
        );
        let r3_body =
            with_handle::<Response, _, _>(h3, |r| r.buffered_body.clone()).expect("R3 is live");
        assert_eq!(r3_body, b"request-3-body");
        drop_handle(h3);
    }

    #[test]
    fn deadline_gated_id_survives_ticks_until_grace_then_recycles() {
        // The LONG-ASYNC use-after-recycle regression — the residual window the
        // one-tick quarantine does NOT cover. Models the HTTP reaper finalizing a
        // response that never ended (`writable_ended` unset — peer disconnect or
        // server force-close) while its handler is still suspended on a slow
        // upstream `await`: response R1 is registered under id `h`; the reaper
        // finalizes the request WITHOUT the handler ending the response
        // (`drop_handle_until(h, grace_deadline)`) because the peer is gone, so
        // `h` enters the deadline-gated quarantine; many pump ticks pass (each
        // draining); then the handler resumes — still within the grace window —
        // and its stale `res.write` fires carrying only the bare id `h`.
        //
        // With a one-tick quarantine, the first drain would have promoted `h`
        // (and a new request could have re-minted it), so the resumed write would
        // mutate a LIVE response — cross-request body corruption that is NOT a
        // write-after-end (the handler never called `end()`). The deadline-gated
        // quarantine keeps `h` parked across EVERY tick until the grace deadline
        // passes, so the stale write no-ops against an empty slot for the whole
        // window — then `h` recycles cleanly once the request is definitively
        // dead.
        let _serial = recycle_serial();

        #[derive(Clone)]
        struct Response {
            buffered_body: Vec<u8>,
        }

        // Register R1 (the suspended handler holds this bare id).
        let h = register_handle(Response {
            buffered_body: b"request-1-body".to_vec(),
        });

        // The reaper finalizes WITHOUT end — defer recycling until a grace
        // deadline well in the future (stand-in for `requestTimeout`).
        let grace = Instant::now() + Duration::from_secs(3600);
        assert!(drop_handle_until(h, grace));

        // Several pump ticks pass. Each drain must leave `h` parked because its
        // deadline has not elapsed — so a new request can never be handed `h`.
        // (Fail-before: a one-tick quarantine promotes `h` on the first drain,
        // making the assertion below fail.)
        for _ in 0..5 {
            collect_unobserved();
            let probe = register_handle(0_i64);
            assert_ne!(
                probe, h,
                "a deadline-gated id must not be recycled before its grace \
                 deadline — reusing it lets a long-suspended handler corrupt a \
                 new request's response"
            );
            drop_handle(probe);
        }

        // The stale write fires against `h`. While `h` is parked it maps to
        // nothing, so the write no-ops against an empty slot — no bleed.
        let appended = with_handle_mut::<Response, _, _>(h, |r| {
            r.buffered_body.extend_from_slice(b"-STALE-WRITE");
        });
        assert!(
            appended.is_none(),
            "a stale write to a deadline-gated id must hit an empty slot, not a \
             live object"
        );

        // Drain the far-future entry away so it can't leak into later tests
        // (its deadline hasn't elapsed, so this is a no-op for `h` — but it
        // clears the one-tick tier). Then prove the elapsed-deadline path DOES
        // recycle: a separate id parked with an already-past deadline is
        // promoted by the very next drain and reused cleanly, carrying no stale
        // state. This is the post-grace tick, modeled deterministically (no
        // sleep) with an id we fully control.
        collect_unobserved();
        let dead = register_handle(Response {
            buffered_body: b"to-be-finalized".to_vec(),
        });
        assert!(drop_handle_until(
            dead,
            Instant::now() - Duration::from_secs(1)
        ));
        // The elapsed-deadline entry is eligible immediately; retry to absorb
        // parallel tests racing the shared freelist (same pattern as
        // `drop_then_register_reusing`).
        let mut recycled = None;
        for _ in 0..10_000 {
            collect_unobserved();
            let candidate = register_handle(Response {
                buffered_body: b"request-2-body".to_vec(),
            });
            if candidate == dead {
                recycled = Some(candidate);
                break;
            }
            drop_handle(candidate);
        }
        let h2 = recycled.expect("an elapsed-deadline id must recycle once its grace passes");
        let body = with_handle::<Response, _, _>(h2, |r| r.buffered_body.clone())
            .expect("the recycled id resolves to the new response");
        assert_eq!(
            body, b"request-2-body",
            "the recycled id carries the NEW response, never the finalized one"
        );
        drop_handle(h2);

        // `h`'s far-future deadline entry stays parked — that is the point of
        // the test. The freelist is bounded and the process-wide registry
        // tolerates a held id, so this leaks nothing that matters across tests.
    }

    #[test]
    fn live_handles_never_share_an_id() {
        // Serialized: this test drains the quarantine, which mutates the shared
        // recycle state the other recycle-sensitive tests depend on.
        let _serial = recycle_serial();

        // Recycling must never hand the same id to two live handles. Hold a
        // batch live (none dropped) and assert every id is distinct, then
        // free them and re-allocate the same count, again all-distinct.
        fn batch_all_distinct() -> Vec<Handle> {
            let live: Vec<Handle> = (0..256).map(|i| register_handle(i as i64)).collect();
            let mut sorted = live.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(
                sorted.len(),
                live.len(),
                "no two concurrently-live handles may share an id"
            );
            live
        }

        let first = batch_all_distinct();
        for h in &first {
            drop_handle(*h);
        }
        // Promote the just-quarantined ids so the next batch reuses them (the
        // host pump's per-tick drain); they must still all be mutually distinct.
        collect_unobserved();
        let second = batch_all_distinct();
        for h in &second {
            drop_handle(*h);
        }
    }

    #[test]
    fn ordinary_quarantine_is_bounded() {
        let registry = NativeRegistrationRegistry::new(1, 20, 4);
        let ids: Vec<_> = (0..12)
            .map(|_| {
                let identity = registry
                    .begin_registration(NativeRegistrationKind::Reserved)
                    .unwrap();
                assert!(registry.publish(identity));
                identity
            })
            .collect();
        for identity in ids {
            assert!(registry.begin_retirement_of(identity));
            assert!(registry.finish_retirement(identity, crate::NativeQuarantine::NextDrain));
        }
        assert_eq!(
            registry.drain(Instant::now()),
            4,
            "ordinary quarantine retains at most four of twelve retirements"
        );
    }

    #[test]
    fn churn_does_not_exhaust_the_id_band() {
        let _serial = recycle_serial();

        // Register/drop churn past the id band size while never holding more
        // than one handle live. With recycling the fresh counter barely
        // moves — each drop refills the freelist the next register drains —
        // so cumulative allocations are decoupled from fresh-id consumption.
        // Without recycling this loop would advance the counter by
        // `iterations` and `next_fresh_handle_id` would PANIC at the
        // `FFI_HANDLE_ID_END` exhaustion check (a fail-before of a different
        // shape: the no-reclaim build can't even complete the loop).
        //
        // Measure the fresh-counter delta directly. Concurrent tests mint a
        // bounded handful of fresh ids; recycling keeps OUR contribution near
        // zero, so the total delta stays tiny in absolute terms.
        let iterations = FFI_HANDLE_ID_END as usize + 8192;
        let before = REGISTRATIONS.next_fresh_id_for_tests();
        for n in 0..iterations {
            let h = register_handle(n as i64);
            assert!(drop_handle(h));
            // The dropped id is quarantined, not yet reusable — drain it back
            // to the freelist (the host pump's per-tick promotion) so the next
            // register reuses it rather than minting fresh and exhausting the
            // band. A no-reclaim build quarantines nothing, so this drain is a
            // no-op and the counter still runs away.
            collect_unobserved();
        }
        let after = REGISTRATIONS.next_fresh_id_for_tests();
        let fresh_minted = (after - before) as usize;
        assert!(
            fresh_minted < 4096,
            "fresh-id consumption ({fresh_minted}) over {iterations} \
             register/drop cycles should stay tiny once ids recycle; a \
             no-reclaim registry would mint one per allocation and exhaust \
             the band"
        );
    }

    // ----------------------------------------------------------------
    // Reserved-id recycling (#6441).
    //
    // `reserve_handle_id` mints a globally-unique id WITHOUT storing a
    // value in `HANDLES` — for a subsystem (perry-ext-net's socket map)
    // that keeps its own object map. Before `free_handle_id` existed
    // nothing ever returned a reserved id, so a long-running server
    // leaked the whole `[1, 0x40000)` band and then crashed. These tests
    // pin the two halves of the fix: reserved ids now recycle through the
    // same quarantine as `drop_handle` ids, and exhaustion degrades to
    // `INVALID_HANDLE` instead of a panic.
    // ----------------------------------------------------------------

    #[test]
    fn fresh_id_or_exhausted_flags_the_band_boundary() {
        let registry = NativeRegistrationRegistry::new(FFI_HANDLE_ID_END - 1, FFI_HANDLE_ID_END, 4);
        assert_eq!(
            registry
                .begin_registration(NativeRegistrationKind::Reserved)
                .unwrap()
                .numeric_id(),
            FFI_HANDLE_ID_END - 1
        );
        assert_eq!(
            registry.begin_registration(NativeRegistrationKind::Reserved),
            Err(crate::NativeRegistrationError::IdExhausted)
        );
    }

    #[test]
    fn reserve_free_reserve_recycles_the_id() {
        let _serial = recycle_serial();

        // Reserve/free churn far past the band size while holding at most one
        // id live. With `free_handle_id` recycling each id through the
        // quarantine, the fresh counter barely moves — cumulative reservations
        // decouple from fresh-id consumption, exactly as `register`/`drop` do.
        //
        // Without recycling, the loop advances the counter by `iterations`,
        // exhausts the band, and trips the `assert_ne!` below on
        // `INVALID_HANDLE`.
        let iterations = FFI_HANDLE_ID_END as usize + 8192;
        let before = REGISTRATIONS.next_fresh_id_for_tests();
        for _ in 0..iterations {
            let id = reserve_handle_id();
            assert_ne!(
                id, INVALID_HANDLE,
                "reserve_handle_id must not run out of ids once freed ids recycle"
            );
            free_handle_id(id);
            // Promote the just-quarantined id back to the freelist (the host
            // pump's per-tick drain) so the next reserve reuses it.
            collect_unobserved();
        }
        let fresh_minted = (REGISTRATIONS.next_fresh_id_for_tests() - before) as usize;
        assert!(
            fresh_minted < 4096,
            "fresh-id consumption ({fresh_minted}) over {iterations} \
             reserve/free cycles should stay tiny once reserved ids recycle"
        );
    }

    #[test]
    fn freed_reserved_id_not_reusable_until_drained() {
        // The ABA guarantee for reserved ids, mirroring
        // `freed_id_is_not_reusable_until_drained_no_cross_request_bleed`: a
        // socket id freed on `'close'` must not be handed to a *new* reservation
        // within the same tick, or a stale JS `socket` reference dispatched
        // before the next drain would alias the new socket (the exact aliasing
        // class #6407 fixes). While quarantined the id maps to nothing, so the
        // stale dispatch spends against an empty slot.
        let _serial = recycle_serial();

        let h = reserve_handle_id();
        assert_ne!(h, INVALID_HANDLE);
        free_handle_id(h);

        // No drain yet: `h` sits in the quarantine, NOT the freelist, so neither
        // a fresh reservation nor a registration can re-mint it this tick. Only
        // the serialized recycle tests call `drain`, and this test holds the
        // lock, so `h` provably stays quarantined here.
        let other_reserved = reserve_handle_id();
        assert_ne!(
            other_reserved, h,
            "a just-freed reserved id must not be reusable within the same tick"
        );
        let other_registered = register_handle(0_i64);
        assert_ne!(
            other_registered, h,
            "a just-freed reserved id must not leak into register_handle this tick"
        );

        // After a drain boundary the id is promoted and eventually reused.
        free_handle_id(other_reserved);
        let reused = drop_then_register_reusing(other_registered, 55_i64);
        assert_eq!(with_handle::<i64, _, _>(reused, |v| *v), Some(55));
        drop_handle(reused);
        collect_unobserved();
    }

    #[test]
    fn free_handle_id_until_holds_reserved_id_past_ticks() {
        // The deadline-gated twin for reserved ids (the reaper's peer-disconnect
        // path in handle-registry terms): a reserved id freed with a future
        // grace deadline stays parked across EVERY drain until the deadline
        // elapses, then recycles cleanly.
        let _serial = recycle_serial();

        let h = reserve_handle_id();
        assert_ne!(h, INVALID_HANDLE);
        free_handle_id_until(h, Instant::now() + Duration::from_secs(3600));

        for _ in 0..5 {
            collect_unobserved();
            let probe = reserve_handle_id();
            assert_ne!(
                probe, h,
                "a deadline-gated reserved id must not recycle before its grace \
                 deadline elapses"
            );
            free_handle_id(probe);
        }

        // An id parked with an already-elapsed deadline is promoted by the very
        // next drain and reused (retry to absorb parallel tests racing the
        // shared freelist, same pattern as `drop_then_register_reusing`).
        let dead = reserve_handle_id();
        free_handle_id_until(dead, Instant::now() - Duration::from_secs(1));
        let mut recycled = false;
        for _ in 0..10_000 {
            collect_unobserved();
            let candidate = reserve_handle_id();
            if candidate == dead {
                recycled = true;
                free_handle_id(candidate);
                break;
            }
            free_handle_id(candidate);
        }
        assert!(
            recycled,
            "an elapsed-deadline reserved id must recycle once its grace passes"
        );
        // `h`'s far-future entry stays parked — the point of the test. The
        // freelist is bounded, so a single held id leaks nothing that matters.
        collect_unobserved();
    }

    #[test]
    fn free_handle_id_ignores_invalid_handle() {
        let _serial = recycle_serial();
        // `reserve_handle_id` returns `INVALID_HANDLE` on exhaustion, so callers
        // free its result unconditionally; freeing the sentinel must be a no-op
        // (never park `0` for reuse — it is the "no handle" value).
        free_handle_id(INVALID_HANDLE);
        free_handle_id_until(INVALID_HANDLE, Instant::now());
        collect_unobserved();
        // `register_handle` never returns `INVALID_HANDLE`, so if `0` had been
        // parked and handed back this would fail its own non-null invariant.
        let h = register_handle(1_i64);
        assert_ne!(h, INVALID_HANDLE);
        drop_handle(h);
    }
}

#[cfg(test)]
#[path = "handle_registration_tests.rs"]
mod registration_tests;

#[cfg(test)]
#[path = "handle_reclaim_tests.rs"]
mod reclaim_tests;

#[cfg(test)]
#[path = "handle_reentry_tests.rs"]
mod reentry_tests;

/// Access the current mutator's bag on an existing native payload record.
/// No caller may retain a reference into the registry across a GC operation.
pub fn native_handle_props(handle: Handle) -> Option<u64> {
    HANDLES.get(&handle).and_then(|entry| entry.props())
}
/// Replace the property bag on the current mutator's native owner.
pub fn set_native_handle_props(handle: Handle, bits: u64) -> bool {
    crate::handle_lifecycle::note_mutable_access(handle);
    let stored = HANDLES
        .get(&handle)
        .is_some_and(|entry| entry.set_props(bits));
    if stored && bits != 0 {
        gc_register_mutable_root_scanner_named("ffi:native-payloads", scan_native_payload_roots);
    }
    stored
}
fn scan_native_payload_roots(visitor: &mut GcRootVisitor<'_>) {
    // Full marks reach the bags of old parked payloads through the id's
    // owner (`ParkedPayloadOwner::edges`); minors and relocation scans
    // rewrite every bag. The bags have their own lock and the visitor runs no
    // registry code, so the shard read locks may stay held.
    let full_mark = visitor.is_full_mark();
    for entry in HANDLES.iter() {
        if full_mark && !crate::handle_lifecycle::payload_edges_are_rooted(*entry.key()) {
            continue;
        }
        entry.with_props_slot(|slot| visitor.visit_nanbox_u64_slot(slot));
    }
    for (id, cell) in DEFERRED.snapshot() {
        if full_mark && !crate::handle_lifecycle::payload_edges_are_rooted(id) {
            continue;
        }
        cell.with_props_slot(|slot| visitor.visit_nanbox_u64_slot(slot));
    }
}
/// Called by the host's existing allocation-range teardown hook.
pub fn clear_native_handle_props_in_ranges(contains: impl Fn(usize) -> bool) {
    for entry in HANDLES.iter() {
        entry.clear_props_if(&contains);
    }
    for (_, cell) in DEFERRED.snapshot() {
        cell.clear_props_if(&contains);
    }
}
