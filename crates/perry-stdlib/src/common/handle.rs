//! Handle registry for managing opaque pointers across FFI boundaries.
//!
//! Since we can't pass Rust ownership across FFI, we store objects in a
//! registry and return integer handles to JavaScript.
//!
//! Payload-map locks never overlap the native registration-state mutex.
//!
//! Payloads live in `perry_ffi::NativePayloadCell`s: a lookup clones the
//! cell's `Arc` and releases the shard lock before caller code runs, so
//! closures may register, look up, take and drop handles (see the cell for
//! the same-thread rules).

use std::any::Any;
use std::sync::Arc;

use dashmap::DashMap;
use perry_ffi::{
    NativeLeaseKind, NativePayloadCell, NativeRegistrationError, NativeRegistrationIdentity,
    NativeRegistrationKind, NativeRegistrationLease, NativeRegistrationRegistry,
    NativeRegistryDomain, PayloadRemoval,
};
use std::sync::LazyLock as Lazy;

/// Handle type - an opaque integer identifier for a managed object
pub type Handle = i64;

/// Invalid handle value (null/undefined)
pub const INVALID_HANDLE: Handle = 0;

/// Global handle registry using DashMap for concurrent access
pub(super) static HANDLES: Lazy<
    DashMap<Handle, Arc<NativePayloadCell>, perry_ffi::HandleIdBuildHasher>,
> = Lazy::new(|| DashMap::with_hasher(perry_ffi::HandleIdBuildHasher::default()));
static DEFERRED: perry_ffi::DeferredCells = perry_ffi::DeferredCells::new();

// Band boundary owned by `perry_runtime::value::addr_class`.
#[cfg(test)]
const COMMON_HANDLE_ID_END: Handle =
    perry_runtime::value::addr_class::COMMON_HANDLE_BAND_END as Handle;

/// Common ids come from perry-ffi's SHARED numeric pool, under this registry's
/// own domain — the same arrangement perry-ext-net uses for its sockets.
///
/// A private counter over the same `[1, COMMON_HANDLE_BAND_END)` band would
/// hand out ids that `perry-ext-*` wrappers also hold, and every consumer that
/// asks "is this id in my registry?" would answer for the wrong object
/// (`events.once(socket, …)` parking its promise on an emitter, #11196).
pub(super) static REGISTRATIONS: Lazy<NativeRegistrationRegistry> =
    Lazy::new(perry_ffi::shared_handle_id_pool);
static COMMON_DOMAIN: Lazy<NativeRegistryDomain> =
    Lazy::new(|| NativeRegistryDomain::new().expect("common native registry domains exhausted"));

pub fn common_handle_registry_domain() -> NativeRegistryDomain {
    *COMMON_DOMAIN
}

/// The shared pool also holds other owners' ids; only ours are reported.
pub fn common_handle_registration(handle: Handle) -> Option<NativeRegistrationIdentity> {
    REGISTRATIONS
        .identity(handle)
        .filter(|identity| identity.domain() == *COMMON_DOMAIN)
}

pub fn acquire_common_handle_registration(
    identity: NativeRegistrationIdentity,
    kind: NativeLeaseKind,
) -> Option<NativeRegistrationLease> {
    if identity.domain() != *COMMON_DOMAIN {
        return None;
    }
    REGISTRATIONS.acquire(identity, kind)
}

/// Native preparation API. Common retirements are parked until a full heap
/// trace proves them unreachable (see `perry_ffi::handle_lifecycle`), never quarantined
/// on a timer, so this drain never makes a common id reusable.
pub fn drain_quarantined_common_handles() -> usize {
    REGISTRATIONS.drain(std::time::Instant::now())
}

pub fn register_handle<T: 'static + Send + Sync>(value: T) -> Handle {
    register_with_identity(|_| value)
}

/// Construct the payload with its final ID before it becomes visible.
pub(crate) fn register_with_identity<T: 'static + Send + Sync>(
    make: impl FnOnce(Handle) -> T,
) -> Handle {
    // An owed handle trace runs here: no lock a root scanner takes may be held.
    perry_runtime::gc::handle_birth_point();
    let identity = match begin_at_birth_point() {
        Ok(identity) => identity,
        Err(error) => {
            drop(make);
            throw_ids_exhausted(error)
        }
    };
    publish_payload(make(identity.numeric_id()), identity)
}

/// [`register_handle`] for a caller with no JavaScript frame to throw into:
/// `None` when the shared band is exhausted. The event loop calls it, whose
/// boundary serves an owed handle trace: no birth point here.
#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) fn try_register_handle<T: 'static + Send + Sync>(value: T) -> Option<Handle> {
    let Ok(identity) = begin_common_registration() else {
        perry_ffi::handle_lifecycle::request_full_trace();
        return None;
    };
    Some(publish_payload(value, identity))
}

/// Native code is done with `handle`: from here on its only owners are
/// JavaScript values, as for [`register_reclaimable_handle`].
pub(crate) fn release_to_js(handle: Handle) {
    release_to_js_through(handle, &COMMON_PAYLOADS);
}

/// [`release_to_js`] for a kind that also keeps state under the id: `owner`
/// drops that state, then does what [`COMMON_PAYLOADS`] does.
pub(crate) fn release_to_js_through(
    handle: Handle,
    owner: &'static dyn perry_ffi::handle_lifecycle::ParkedPayloadOwner,
) {
    if let Some(identity) = common_handle_registration(handle)
        && !perry_ffi::handle_lifecycle::is_parked(handle)
    {
        perry_ffi::handle_lifecycle::park_reclaimable(identity, owner);
    }
}

/// Drop every registered `T` that `select` picks.
#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) fn drop_handles_where<T: 'static + Send + Sync>(select: impl Fn(&T) -> bool) {
    let ids: Vec<Handle> = HANDLES
        .iter()
        .filter(|entry| entry.is::<T>())
        .map(|entry| *entry.key())
        .collect();
    for id in ids {
        if with_handle::<T, _, _>(id, &select) == Some(true) {
            drop_handle(id);
        }
    }
}

/// Register a payload whose only owners are JavaScript values (#11453): it is
/// dropped, and its id recycled, once a full heap trace finds no value naming
/// it. Use it only for kinds no native table refers to by id — a digest, a
/// cipher, a string decoder. A payload that later gains id-keyed native state
/// must call [`retain_strongly`] first.
pub fn register_reclaimable_handle<T: 'static + Send + Sync>(value: T) -> Handle {
    // As in `register_with_identity`.
    perry_runtime::gc::handle_birth_point();
    let identity = match begin_at_birth_point() {
        Ok(identity) => identity,
        Err(error) => {
            drop(value);
            throw_ids_exhausted(error)
        }
    };
    let handle = publish_payload(value, identity);
    perry_ffi::handle_lifecycle::park_reclaimable(identity, &COMMON_PAYLOADS);
    handle
}

/// The common payload map as the owner of its reclaimable ids.
pub(crate) struct CommonPayloads;

impl perry_ffi::handle_lifecycle::ParkedPayloadOwner for CommonPayloads {
    fn release(&self, identity: NativeRegistrationIdentity) {
        // A concurrent `drop_handle` may have retired it already; that path
        // parked the id itself and owns it now.
        if !REGISTRATIONS.begin_retirement_of(identity) {
            return;
        }
        let removal = unpublish(identity.numeric_id());
        assert!(REGISTRATIONS.finish_retirement_reusable(identity));
        drop(removal);
    }

    fn edges(&self, id: Handle, out: &mut Vec<u64>) {
        out.extend(native_property_bag(id));
    }
}

pub(crate) static COMMON_PAYLOADS: CommonPayloads = CommonPayloads;

pub use perry_ffi::handle_lifecycle::{parked_handle_count, retain_strongly};

fn begin_common_registration() -> Result<NativeRegistrationIdentity, NativeRegistrationError> {
    perry_ffi::handle_lifecycle::note_registration();
    REGISTRATIONS.begin_registration_in_domain(*COMMON_DOMAIN, NativeRegistrationKind::Payload)
}

/// [`begin_common_registration`] where a collection may run: with no id left, the ids
/// nothing names are freed first.
fn begin_at_birth_point() -> Result<NativeRegistrationIdentity, NativeRegistrationError> {
    begin_common_registration().or_else(|error| {
        perry_ffi::handle_lifecycle::retry_with_freed_ids(error, begin_common_registration)
    })
}

/// True exhaustion — every id in the shared band is live or still named by a
/// reachable JS value — is a catchable `Error` with code
/// `ERR_PERRY_HANDLE_IDS_EXHAUSTED`, not a process abort. Reclamation of
/// parked ids is requested first, so a later registration can succeed.
fn throw_ids_exhausted(error: NativeRegistrationError) -> ! {
    perry_ffi::handle_lifecycle::request_full_trace();
    let message = format!(
        "Perry native handle ids exhausted ({error:?}): all {} ids of the shared handle \
         band are live or still referenced by JavaScript values",
        perry_runtime::value::addr_class::COMMON_HANDLE_BAND_END - 1
    );
    perry_runtime::fs::validate::throw_error_with_code(&message, "ERR_PERRY_HANDLE_IDS_EXHAUSTED")
}

/// Explicit insertion rejects any slot that has not completed retirement,
/// quarantine, and lease release. It never replaces an existing payload.
pub fn register_handle_with_id<T: 'static + Send + Sync>(value: T, handle: Handle) -> Handle {
    let identity = REGISTRATIONS
        .begin_registration_with_id_in_domain(
            *COMMON_DOMAIN,
            handle,
            NativeRegistrationKind::Payload,
        )
        .expect("common explicit native handle id is unavailable");
    publish_payload(value, identity)
}

fn publish_payload<T: 'static + Send + Sync>(
    value: T,
    identity: NativeRegistrationIdentity,
) -> Handle {
    let handle = identity.numeric_id();
    let previous = HANDLES.insert(handle, NativePayloadCell::new(value));
    assert!(
        previous.is_none(),
        "pending Common id must have an empty payload slot"
    );
    assert!(REGISTRATIONS.publish(identity));
    if perry_runtime::hot_diag::receiver_repr_on() {
        perry_runtime::hot_diag::receiver_repr_note_constructed(
            perry_runtime::hot_diag::ReceiverReprFamily::Common,
        );
    }
    handle
}

/// #11471: `HANDLES` is process-global, but some payload types store JS values
/// (closure pointers, NaN-boxed values, promise pointers) of the thread that
/// created or mutated them. When that thread exits its arena is freed and a
/// surviving thread may reuse the addresses, while every thread's GC scanner
/// still walks `HANDLES` (`scan_native_payload_roots`).
///
/// The registry is type-erased, so it cannot see inside a payload itself. A
/// payload type that holds GC values registers a releaser here (from a `Once`
/// on its own insert path, before its first GC value is stored); at thread exit
/// [`release_handle_payloads_in_freed_ranges`] hands every payload of that type
/// to it. The releaser neutralizes the slots that name freed memory and returns
/// `true` if the whole payload should instead be dropped (retired exactly like
/// `drop_handle`). A releaser runs inside the exiting thread's TLS destructor
/// with the payload's cell write-locked: it must not touch thread-locals,
/// allocate on the GC heap, or call JS.
type ErasedPayloadReleaser = std::sync::Arc<
    dyn Fn(&mut (dyn Any + Send + Sync), &perry_runtime::arena::thread_exit::FreedRanges) -> bool
        + Send
        + Sync,
>;

static PAYLOAD_RELEASERS: std::sync::Mutex<Vec<(std::any::TypeId, ErasedPayloadReleaser)>> =
    std::sync::Mutex::new(Vec::new());

/// Register `release` for every `HANDLES` payload of type `T` (see
/// [`ErasedPayloadReleaser`]). Idempotent per type: the first registration wins.
pub fn register_handle_payload_releaser<T: 'static + Send + Sync>(
    release: fn(&mut T, &perry_runtime::arena::thread_exit::FreedRanges) -> bool,
) {
    static REGISTER_HOOK: std::sync::Once = std::sync::Once::new();
    REGISTER_HOOK.call_once(|| {
        perry_runtime::arena::thread_exit::register_thread_exit_range_hook(
            release_handle_payloads_in_freed_ranges,
        )
    });
    let type_id = std::any::TypeId::of::<T>();
    let mut releasers = PAYLOAD_RELEASERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if releasers.iter().any(|(existing, _)| *existing == type_id) {
        return;
    }
    releasers.push((
        type_id,
        std::sync::Arc::new(move |payload, freed| {
            payload
                .downcast_mut::<T>()
                .is_some_and(|payload| release(payload, freed))
        }),
    ));
}

/// Thread-exit hook (#11471): run each registered payload releaser over the
/// payloads of its type, then retire the payloads a releaser asked to drop.
/// Payload types with no releaser hold no GC value and are left alone.
pub(crate) fn release_handle_payloads_in_freed_ranges(
    freed: &perry_runtime::arena::thread_exit::FreedRanges,
) {
    clear_native_payload_bags_in_freed_ranges(freed);
    let releasers: Vec<(std::any::TypeId, ErasedPayloadReleaser)> = PAYLOAD_RELEASERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if releasers.is_empty() {
        return;
    }
    for (handle, cell, release) in releasable_cells(&releasers) {
        if cell.scan_any_mut(|payload| release(payload, freed)) == Some(true) {
            // A deferred cell is already unregistered; its borrow drops it.
            if let Some(handle) = handle {
                drop(remove_payload(handle));
            }
        }
    }
}

/// The registered cells (with their ids) and the deferred ones (without)
/// whose payload type has a releaser.
fn releasable_cells(
    releasers: &[(std::any::TypeId, ErasedPayloadReleaser)],
) -> Vec<(
    Option<Handle>,
    Arc<NativePayloadCell>,
    ErasedPayloadReleaser,
)> {
    let release_of = |cell: &NativePayloadCell| {
        releasers
            .iter()
            .find(|(id, _)| *id == cell.payload_type_id())
            .map(|(_, release)| Arc::clone(release))
    };
    let mut cells: Vec<_> = HANDLES
        .iter()
        .filter_map(|entry| {
            let release = release_of(entry.value())?;
            Some((Some(*entry.key()), Arc::clone(entry.value()), release))
        })
        .collect();
    cells.extend(
        DEFERRED
            .snapshot()
            .into_iter()
            .filter_map(|(_, cell)| Some((None, Arc::clone(&cell), release_of(&cell)?))),
    );
    cells
}

/// The cell registered under `handle`; the shard lock is released on return.
#[inline]
fn cell(handle: Handle) -> Option<Arc<NativePayloadCell>> {
    HANDLES.get(&handle).map(|entry| Arc::clone(entry.value()))
}

/// Get a reference to a registered object and execute a closure with it.
/// This is the safe way to access handle data without lifetime issues. No
/// registry lock is held while `f` runs, so `f` may register, look up, take
/// and drop handles. Inside a `with_handle` closure of the same handle on this
/// thread (at any depth) this runs `f`; it returns `None` without running `f`
/// when the handle is unknown, holds another type, or was removed.
pub fn with_handle<T: 'static + Send + Sync, R, F: FnOnce(&T) -> R>(
    handle: Handle,
    f: F,
) -> Option<R> {
    NativePayloadCell::with_entry(HANDLES.get(&handle)?, f)
}

/// Get a reference to a registered object.
/// SAFETY: The returned reference is only valid while the handle exists.
/// The caller must ensure the handle is not removed while the reference is in use.
/// Inside a `with_handle` closure of the same handle it returns the pointer
/// without waiting.
pub fn get_handle<T: 'static + Send + Sync>(handle: Handle) -> Option<&'static T> {
    // SAFETY: the payload is boxed and does not move while registered; the
    // caller sequences removals against the returned reference.
    cell(handle)?.payload_ptr::<T>().map(|ptr| unsafe { &*ptr })
}

/// Get a mutable reference to a registered object (use with caution). Waits
/// for other threads' borrows while forming the pointer; inside a
/// `with_handle` closure of the same handle it returns it without waiting.
pub fn get_handle_mut<T: 'static + Send + Sync>(handle: Handle) -> Option<&'static mut T> {
    // SAFETY: as `get_handle`; exclusivity is the caller's contract.
    cell(handle)?
        .payload_ptr_mut::<T>()
        .map(|ptr| unsafe { &mut *ptr })
}

/// Remove and return a registered object. Inside a `with_handle` closure of
/// the same handle on this thread (at any depth) the value cannot be moved
/// out: this returns `None`, removes nothing and the handle stays registered.
/// Another thread's borrow is waited for.
pub fn take_handle<T: 'static + Send + Sync>(handle: Handle) -> Option<T> {
    if cell(handle).is_some_and(|cell| cell.borrowed_here()) {
        return None;
    }
    remove_payload(handle)
        .and_then(|boxed| boxed.downcast::<T>().ok())
        .map(|boxed| *boxed)
}

/// Remove a registered object. Inside a closure borrowing the same handle on
/// this thread, the handle goes at once (later lookups return `None`, this
/// returns `true`) and the payload is dropped when the outermost such closure
/// returns. Another thread's borrow is waited for.
pub fn drop_handle(handle: Handle) -> bool {
    let Some(identity) = common_handle_registration(handle) else {
        return false;
    };
    if !REGISTRATIONS.begin_retirement_of(identity) {
        return false;
    }
    let removal = unpublish(handle);
    perry_ffi::handle_lifecycle::park_retired(identity);
    matches!(
        removal,
        Some(PayloadRemoval::Taken(_) | PayloadRemoval::Deferred)
    )
}

/// Retirement parks the id until a full heap trace proves no JS value still
/// holds it (`perry_ffi::handle_lifecycle`), then recycles it. A timer quarantine would
/// recycle ids that JS still holds as bare numbers, with no lease to stop it.
fn remove_payload(handle: Handle) -> Option<Box<dyn Any + Send + Sync>> {
    let identity = common_handle_registration(handle)?;
    if !REGISTRATIONS.begin_retirement_of(identity) {
        return None;
    }
    let removal = unpublish(handle);
    perry_ffi::handle_lifecycle::park_retired(identity);
    match removal {
        Some(PayloadRemoval::Taken(payload)) => Some(payload),
        _ => None,
    }
}

/// Take the cell out of the map and the payload out of the cell, with no
/// registry lock held. A thread borrowing the cell defers the drop.
fn unpublish(handle: Handle) -> Option<PayloadRemoval> {
    let (_, cell) = HANDLES.remove(&handle)?;
    Some(cell.remove(handle, &DEFERRED))
}

/// Check if a handle exists
pub fn handle_exists(handle: Handle) -> bool {
    HANDLES.contains_key(&handle)
}

/// Diagnostic: total number of registered handles.
/// Useful for detecting handle leaks in long-running services.
#[unsafe(no_mangle)]
pub extern "C" fn js_handle_count() -> i64 {
    HANDLES.len() as i64
}

/// Clone a handle's value if it implements Clone
pub fn clone_handle<T: 'static + Send + Sync + Clone>(handle: Handle) -> Option<Handle> {
    let cloned = with_handle(handle, |value: &T| value.clone());
    cloned.map(register_handle)
}

// Adapter tests share ordering with the original handle tests. They do not
// drive the process-global Common drain: other stdlib modules still use bare ids.
#[cfg(test)]
pub(crate) static REGISTRATION_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_register_and_get() {
        let _serial = REGISTRATION_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let value = String::from("test");
        let handle = register_handle(value);

        assert!(handle != INVALID_HANDLE);
        assert!(handle < COMMON_HANDLE_ID_END);

        let retrieved: Option<&String> = get_handle(handle);
        assert!(retrieved.is_some());
        assert_eq!(retrieved.unwrap(), "test");
    }

    #[test]
    fn test_take_handle() {
        let _serial = REGISTRATION_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let value = 42i32;
        let handle = register_handle(value);

        let taken: Option<i32> = take_handle(handle);
        assert_eq!(taken, Some(42));

        // Handle should no longer exist
        let retrieved: Option<&i32> = get_handle(handle);
        assert!(retrieved.is_none());
    }

    #[test]
    fn thread_exit_releasers_cover_a_payload_dropped_in_its_own_closure() {
        struct Released;
        let release: ErasedPayloadReleaser = Arc::new(|_, _| true);
        let releasers = [(std::any::TypeId::of::<Released>(), release)];
        let handle = register_handle(Released);
        let covered = with_handle(handle, |_: &Released| {
            assert!(drop_handle(handle));
            releasable_cells(&releasers)
                .iter()
                .map(|(id, _, _)| *id)
                .collect::<Vec<_>>()
        });
        assert_eq!(covered, Some(vec![None]), "the deferred payload has no id");
        assert!(releasable_cells(&releasers).is_empty());
    }
}

#[cfg(test)]
#[path = "handle_registration_tests.rs"]
mod registration_tests;

pub(crate) fn native_property_bag(handle: Handle) -> Option<u64> {
    HANDLES.get(&handle).and_then(|entry| entry.props())
}
pub(crate) fn set_native_property_bag(handle: Handle, bits: u64) -> bool {
    perry_ffi::handle_lifecycle::note_mutable_access(handle);
    let stored = HANDLES
        .get(&handle)
        .is_some_and(|entry| entry.set_props(bits));
    if stored && bits != 0 {
        perry_ffi::gc_register_mutable_root_scanner_named(
            "stdlib:native-payloads",
            scan_native_payload_roots,
        );
        perry_runtime::arena::thread_exit::register_thread_exit_range_hook(
            release_handle_payloads_in_freed_ranges,
        );
    }
    stored
}
fn scan_native_payload_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    // Full marks reach parked owners through the existing handle observer.
    // Minors and relocation scans rewrite every bag owned by this mutator.
    // The bags have their own lock and the visitor runs no registry code.
    for entry in HANDLES.iter() {
        visitor.payload(*entry.key(), |visitor| {
            entry.with_props_slot(|slot| visitor.visit_nanbox_u64_slot(slot));
        });
    }
    for (id, cell) in DEFERRED.snapshot() {
        visitor.payload(id, |visitor| {
            cell.with_props_slot(|slot| visitor.visit_nanbox_u64_slot(slot));
        });
    }
}
pub(crate) fn clear_native_payload_bags_in_freed_ranges(
    freed: &perry_runtime::arena::thread_exit::FreedRanges,
) {
    for entry in HANDLES.iter() {
        entry.clear_props_if(|address| freed.contains(address));
    }
    for (_, cell) in DEFERRED.snapshot() {
        cell.clear_props_if(|address| freed.contains(address));
    }
    perry_ffi::clear_native_handle_props_in_ranges(|address| freed.contains(address));
}
