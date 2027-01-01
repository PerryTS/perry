//! GC-managed opaque native handles for external native-library bindings.
//!
//! A native handle is a Perry heap value whose payload contains only native
//! metadata and a raw resource pointer, plus optional traced owner and callbacks slots for
//! callback payloads. The resource pointer is not a Perry heap edge and
//! finalizers must be basic native cleanup callbacks only.

use std::collections::hash_map::DefaultHasher;
use std::ffi::c_void;
use std::hash::{Hash, Hasher};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const NATIVE_HANDLE_MAGIC: u64 = 0x5045_5252_5948_4e44; // "PERRYHND"
const DEBUG_NAME_CAP: usize = 64;

const OWNERSHIP_NULL: u8 = 0;
pub(crate) const OWNERSHIP_BORROWED: u8 = 1;
const OWNERSHIP_OWNED: u8 = 2;

const THREAD_ANY: u8 = 0;
const THREAD_MAIN: u8 = 1;
pub(crate) const THREAD_CREATOR: u8 = 2;

#[cfg(test)]
pub(crate) static PAYLOAD_FINALIZED: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

static MAIN_THREAD_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) type NativeHandleFinalizer = unsafe extern "C" fn(*mut c_void, *mut c_void);
use crate::native_payload::ReleaseKind;

/// GC payload for a Perry native handle.
#[repr(C)]
pub struct NativeHandleHeader {
    pub magic: u64,
    pub type_id: u64,
    pub resource_ptr: *mut c_void,
    pub ownership: u8,
    pub nullable: u8,
    pub thread_affinity: u8,
    pub finalized: u8,
    pub refs: u32,
    // On 32-bit targets use the old creator-id alignment padding for the
    // finalizer, and pack the bounded (<=64) debug length into one byte.
    // This pays for the 64-bit owner word without growing the legacy cell.
    #[cfg(target_pointer_width = "32")]
    pub finalizer: *mut c_void,
    pub creator_thread_id: u64,
    #[cfg(target_pointer_width = "64")]
    pub finalizer: *mut c_void,
    pub owner: u64,
    #[cfg(target_pointer_width = "64")]
    pub debug_name_len: u16,
    pub busy: u16,
    #[cfg(target_pointer_width = "32")]
    pub debug_name_len: u8,
    pub flags: u8,
    #[cfg(target_pointer_width = "64")]
    pub _pad1: [u8; 3],
    #[cfg(target_pointer_width = "32")]
    pub _pad1: [u8; 0],
    pub debug_name: [u8; DEBUG_NAME_CAP],
    /// Native bytes this cell's resource holds, reported to the collector
    /// through `gc_note_external_side_alloc` while the resource is live and
    /// released by release or `finalize_once` (#11919 P0). 0 for C resources, whose size
    /// the runtime cannot know.
    pub external_bytes: u64,
}

const CELL_SIZE: usize = if cfg!(target_pointer_width = "64") {
    136
} else if std::mem::align_of::<u64>() == 8 {
    128
} else {
    124
};
const _: () = assert!(std::mem::size_of::<NativeHandleHeader>() == CELL_SIZE);

#[inline]
pub(crate) fn current_thread_id() -> u64 {
    // Cached per thread: a Rust-payload method checks it on every call, and
    // hashing `std::thread::current().id()` clones an `Arc` and runs SipHash.
    thread_local! {
        static CURRENT_THREAD_ID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    #[cold]
    #[optimize(size)]
    #[inline(never)]
    fn compute() -> u64 {
        let mut hasher = DefaultHasher::new();
        std::thread::current().id().hash(&mut hasher);
        hasher.finish()
    }
    CURRENT_THREAD_ID
        .try_with(|cached| {
            let id = cached.get();
            if id != 0 {
                return id;
            }
            let id = compute();
            cached.set(id);
            id
        })
        .unwrap_or_else(|_| compute())
}

/// The OS thread id, with NO thread-local storage behind it.
///
/// `std::thread::current()` panics when called for the first time on a thread
/// whose TLS has already been destroyed — and the per-thread teardown funnel
/// (`js_gc_release_current_thread_collection_side_allocations`) runs exactly
/// there: a tokio worker unwinding at process exit aborted the whole run
/// through the schedule's exit summary (#7741 audit). Handle-ownership checks
/// keep the hashed-`ThreadId` scheme above (an OS id can be recycled after a
/// thread dies, which those checks must not confuse); this one exists solely
/// for teardown-path "am I the main thread" reads, where the main thread is
/// alive by definition and the caller may already be TLS-dead.
fn current_os_thread_id() -> u64 {
    #[cfg(unix)]
    {
        unsafe { libc::pthread_self() as u64 }
    }
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentThreadId() -> u32;
        }
        u64::from(unsafe { GetCurrentThreadId() })
    }
    // WASI preview 2 is single-threaded (#11377): the one thread is the main
    // thread. Non-zero, because `MAIN_OS_THREAD_ID == 0` means "not recorded".
    #[cfg(target_os = "wasi")]
    {
        1
    }
}

static MAIN_OS_THREAD_ID: AtomicU64 = AtomicU64::new(0);

pub(crate) fn runtime_main_thread_id() -> u64 {
    let current = current_thread_id();
    match MAIN_THREAD_ID.compare_exchange(0, current, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => current,
        Err(existing) => existing,
    }
}

/// Record the CALLING thread as the owner of teardown-path once-only
/// diagnostics, first caller wins. Separate from [`runtime_main_thread_id`]'s
/// capture on purpose: that one races among every handle-creating thread, so
/// piggy-backing the OS id on its winning arm leaves the word 0 whenever a
/// handle call recorded main first — and a 0 here reads as "unrecorded",
/// which waves EVERY thread through [`is_main_thread_or_unrecorded`] and
/// reintroduces the worker-teardown print this exists to prevent.
#[cfg(test)]
pub(crate) fn record_diagnostics_owner_thread() {
    let _ = MAIN_OS_THREAD_ID.compare_exchange(
        0,
        current_os_thread_id(),
        Ordering::AcqRel,
        Ordering::Acquire,
    );
}

/// True on the runtime's main thread, or when the main thread has not been
/// recorded yet. The unrecorded case returns `true` on purpose: callers use
/// this to gate a once-only diagnostic, and never emitting is worse than
/// emitting from a not-yet-identified thread. Pure read — unlike
/// [`runtime_main_thread_id`] it does not capture the caller as main.
///
/// Compares OS thread ids, not the hashed `ThreadId`, because its callers sit
/// on the per-thread teardown funnel where `std::thread::current()` is not
/// callable — see [`current_os_thread_id`].
pub(crate) fn is_main_thread_or_unrecorded() -> bool {
    match MAIN_OS_THREAD_ID.load(Ordering::Acquire) {
        0 => true,
        main => current_os_thread_id() == main,
    }
}

#[cold]
pub(crate) fn throw_type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn type_id_from_parts(ptr: *const u8, len: usize) -> u64 {
    let bytes = if ptr.is_null() || len == 0 {
        b"handle"
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn init_debug_name(dst: &mut [u8; DEBUG_NAME_CAP], ptr: *const u8, len: usize) -> u16 {
    dst.fill(0);
    let bytes = if ptr.is_null() || len == 0 {
        b"handle".as_slice()
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    let copy_len = bytes.len().min(DEBUG_NAME_CAP);
    dst[..copy_len].copy_from_slice(&bytes[..copy_len]);
    copy_len as u16
}

/// The one function that allocates a native handle cell. Never inlined: the
/// effects analyzer finds what can create such a cell as the callers of this
/// name (`perry-gc-effects`, `native_births.rs`), and an archive without the
/// name is an error there.
#[inline(never)]
unsafe fn native_handle_new(
    resource_ptr: i64,
    HandleSpec {
        type_id,
        ownership,
        nullable,
        thread_affinity,
        finalizer,
        debug_name_ptr,
        debug_name_len,
    }: HandleSpec,
    callbacks: bool,
    #[cfg(feature = "native-host-wasm")] permitted: bool,
) -> f64 {
    #[cfg(feature = "native-host-wasm")]
    assert!(
        !crate::gc::host_active() || permitted,
        "native handle family not admitted"
    );
    #[cfg(all(feature = "external-gc", not(feature = "native-host-wasm")))]
    assert!(
        !crate::gc::host_active(),
        "native handle family not admitted"
    );

    let ptr_value = resource_ptr as *mut c_void;
    let stored_ownership = if ptr_value.is_null() {
        OWNERSHIP_NULL
    } else {
        ownership
    };
    let handle = crate::gc::gc_malloc(
        if callbacks {
            std::mem::size_of::<crate::native_payload::NativeCallbackCell>()
        } else {
            std::mem::size_of::<NativeHandleHeader>()
        },
        crate::gc::GC_TYPE_NATIVE_HANDLE,
    ) as *mut NativeHandleHeader;
    (*handle).magic = NATIVE_HANDLE_MAGIC;
    (*handle).type_id = type_id as u64;
    (*handle).resource_ptr = ptr_value;
    (*handle).ownership = stored_ownership;
    (*handle).nullable = if nullable != 0 { 1 } else { 0 };
    (*handle).thread_affinity = match thread_affinity as u8 {
        THREAD_MAIN => THREAD_MAIN,
        THREAD_CREATOR => THREAD_CREATOR,
        _ => THREAD_ANY,
    };
    (*handle).finalized = 0;
    (*handle).refs = 0;
    (*handle).creator_thread_id = current_thread_id();
    (*handle).finalizer = if stored_ownership == OWNERSHIP_OWNED {
        finalizer
    } else {
        ptr::null_mut()
    };
    (*handle).owner = 0;
    (*handle).debug_name_len = init_debug_name(
        &mut (*handle).debug_name,
        debug_name_ptr,
        debug_name_len.max(0) as usize,
    ) as _;
    (*handle).busy = 0;
    (*handle).flags = 0;
    if callbacks {
        (*handle).flags |= crate::native_payload::CALLBACK_STORAGE;
        (*(handle as *mut crate::native_payload::NativeCallbackCell)).callbacks = 0;
    }
    (*handle)._pad1 = Default::default();
    (*handle).external_bytes = 0;
    f64::from_bits(crate::value::JSValue::pointer(handle as *const u8).bits())
}

/// What the binding declares of its handle.
struct HandleSpec {
    type_id: i64,
    ownership: u8,
    nullable: i32,
    thread_affinity: i32,
    finalizer: *mut c_void,
    debug_name_ptr: *const u8,
    debug_name_len: i64,
}

unsafe fn handle_from_value(value: f64) -> *mut NativeHandleHeader {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    if !js_value.is_pointer() {
        return ptr::null_mut();
    }
    let handle = js_value.as_pointer::<NativeHandleHeader>() as *mut NativeHandleHeader;
    // #7531: `value` arrives at every native-handle API boundary (finalize,
    // resource-pointer access, thread-affinity checks, ...) as an arbitrary
    // POINTER_TAG payload, so it can be a fetch/zlib/proxy/common-registry
    // handle id rather than a real heap object. The old magnitude floor
    // (0x1008) sits below every handle band, so a banded id reached the
    // GcHeader deref below.
    if handle.is_null() || !crate::value::addr_class::is_plausible_heap_addr(handle as usize) {
        return ptr::null_mut();
    }
    if known_handles::holds(handle as usize) {
        return handle;
    }
    let gc_header =
        (handle as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if !crate::gc::gc_malloc_header_is_tracked(gc_header) {
        return ptr::null_mut();
    }
    if (*gc_header).obj_type != crate::gc::GC_TYPE_NATIVE_HANDLE {
        return ptr::null_mut();
    }
    if (*handle).magic != NATIVE_HANDLE_MAGIC {
        return ptr::null_mut();
    }
    known_handles::add(handle as usize);
    handle
}

/// The handles this thread proved last: a program passes the same few objects
/// to a native library again and again, and each proof is a search in the
/// table of all `gc_malloc` cells. An entry leaves when its cell is freed.
mod known_handles {
    use std::cell::Cell;

    const SLOTS: usize = 8;

    crate::perry_thread_local! {
        static KNOWN: [Cell<usize>; SLOTS] = const { [const { Cell::new(0) }; SLOTS] };
    }

    fn slot(cell: usize) -> usize {
        (cell >> 4) % SLOTS
    }

    /// In an entry: this thread is the creator the cell asks for. A cell is
    /// aligned, so its address has the bit free; who created it never changes.
    const CREATED_HERE: usize = 1;

    #[inline]
    pub(super) fn holds(cell: usize) -> bool {
        KNOWN
            .try_with(|known| known[slot(cell)].get() & !CREATED_HERE == cell)
            .unwrap_or(false)
    }

    #[inline]
    pub(super) fn holds_created_here(cell: usize) -> bool {
        KNOWN
            .try_with(|known| known[slot(cell)].get() == cell | CREATED_HERE)
            .unwrap_or(false)
    }

    /// Only for a cell that `holds` knows.
    pub(super) fn mark_created_here(cell: usize) {
        let _ = KNOWN.try_with(|known| {
            let known = &known[slot(cell)];
            if known.get() == cell {
                known.set(cell | CREATED_HERE);
            }
        });
    }

    pub(super) fn add(cell: usize) {
        // The cells of a host heap leave without a word.
        #[cfg(feature = "external-gc")]
        if crate::gc::host_active() {
            return;
        }
        let _ = KNOWN.try_with(|known| known[slot(cell)].set(cell));
    }

    pub(super) fn forget(cell: usize) {
        let _ = KNOWN.try_with(|known| {
            let known = &known[slot(cell)];
            if known.get() & !CREATED_HERE == cell {
                known.set(0);
            }
        });
    }
}

unsafe fn finalize_once(handle: *mut NativeHandleHeader) -> bool {
    finalize_once_with(handle, true)
}

/// Run the resource's finalizer at most once and release its external bytes.
///
/// `account` is false only on the thread-teardown path, where the collector's
/// thread-local pacing counters may already be destroyed and no longer matter.
unsafe fn finalize_once_with(handle: *mut NativeHandleHeader, account: bool) -> bool {
    release_once_with(handle, |owed| owed.run(account))
}

/// The release a dead or closed cell owes: its drop function (`None` when the
/// cell owns nothing to drop), the resource, and the external bytes the
/// resource still holds (0 once a collection queued it: it released them). The resource is a separate native allocation, never
/// the cell, so it outlives the reclaimed cell.
struct OwedRelease {
    finalizer: Option<NativeHandleFinalizer>,
    resource: *mut c_void,
    bytes: u64,
    /// What `finalizer` may touch: where a queued release may run.
    kind: ReleaseKind,
}

impl OwedRelease {
    /// Drop the resource, then stop charging its bytes.
    unsafe fn run(self, account: bool) {
        if let Some(finalizer) = self.finalizer {
            finalizer(self.resource, ptr::null_mut());
        }
        if account && self.bytes != 0 {
            crate::gc::gc_note_external_side_free(self.bytes as usize);
        }
    }
}

/// This thread's owed releases, oldest first, one FIFO per [`ReleaseKind`]:
/// the two kinds run at different points, and a leaf release cannot tell in
/// which order it ran. [`release_thread_handles`] empties both at the thread's
/// end; the destructor runs leaf releases only.
struct DeferredReleases {
    leaf: std::cell::RefCell<std::collections::VecDeque<OwedRelease>>,
    foreign: std::cell::RefCell<std::collections::VecDeque<OwedRelease>>,
}

impl DeferredReleases {
    fn of(
        &self,
        kind: ReleaseKind,
    ) -> &std::cell::RefCell<std::collections::VecDeque<OwedRelease>> {
        match kind {
            ReleaseKind::Leaf => &self.leaf,
            ReleaseKind::Foreign => &self.foreign,
        }
    }
}

impl Drop for DeferredReleases {
    fn drop(&mut self) {
        // A foreign release may use any thread-local, and some are gone by
        // now. One that is still queued here belongs to a thread that ended
        // without its end point: its resource stays.
        for owed in self.leaf.get_mut().drain(..) {
            unsafe { owed.run(false) };
        }
    }
}

crate::perry_thread_local! {
    static DEFERRED_RELEASES: DeferredReleases = DeferredReleases {
        leaf: std::cell::RefCell::new(std::collections::VecDeque::new()),
        foreign: std::cell::RefCell::new(std::collections::VecDeque::new()),
    };
}

/// Releases of one kind one service point runs before it returns to the program; the
/// rest wait for the next point, which the remainder re-arms. Bounds the
/// mutator time one safepoint spends on native drops.
const OWED_RELEASE_BATCH: usize = 64;

/// A collection's finalize of a dead cell: this collector's sweep, or the host
/// collector's finalize (SW2 contract, which may run inside a no-collect
/// region). A collection never runs foreign code (a C finalizer, a Rust
/// payload's drop): the cell is detached now, the drop is queued on this
/// thread's FIFO of its [`ReleaseKind`] and the precise safepoint poll is
/// armed, so a later point of the program runs it on this thread, outside
/// every collection: any service point for a leaf release
/// ([`drain_leaf_releases`]), only a point no runtime frame holds state above
/// for a foreign one ([`drain_deferred_releases`]).
///
/// The cell's external bytes are released here, by the collection whose
/// verdict made them garbage, exactly as before the drop moved out: every
/// post-collection pacing baseline reads the live external bytes as "what
/// survived", and no later collection can reclaim bytes that only the queued
/// drop frees. (Kept charged until the drop, they re-based every band on dead
/// bytes: fulls 177 -> 34 and peak RSS 332 -> 1000 MB on the GCC1 zlib bench.)
pub(crate) unsafe fn finalize_native_handle_for_gc(handle: *mut NativeHandleHeader) {
    known_handles::forget(handle as usize);
    #[cfg(debug_assertions)]
    if !(*handle).resource_ptr.is_null() {
        crate::native_object::assert_not_in_table(handle);
    }
    let _ = release_once_with(handle, |mut owed| {
        let bytes = std::mem::take(&mut owed.bytes);
        if bytes != 0 {
            crate::gc::gc_note_external_side_free(bytes as usize);
        }
        if owed.finalizer.is_none() {
            return;
        }
        let mut owed = Some(owed);
        let queued = DEFERRED_RELEASES.try_with(|queue| {
            let owed = owed.take().expect("owed release");
            queue.of(owed.kind).borrow_mut().push_back(owed)
        });
        match (queued, owed) {
            (Ok(()), _) => crate::gc::arm_precise_safepoint(),
            // The thread's queue is already destroyed: only a leaf release may
            // still run (`DeferredReleases::drop`).
            (Err(_), Some(owed)) if owed.kind == ReleaseKind::Leaf => owed.run(false),
            (Err(_), _) => {}
        }
    });
}

/// Run a queued foreign release. Nothing above it can receive what it throws:
/// the frame is whatever reached a service point, and compiled code there may
/// have no unwind edge. The error is the program's, as `uncaughtException`, at
/// its next microtask boundary, as Node reports the throw of a finalizer. A
/// landing abandons the frames up to its trap, so the trap stands here, below
/// the drains and their state.
///
/// An explicit release (`finalize_once`) has a caller, who gets the error.
#[cold]
#[inline(never)]
unsafe fn run_queued_foreign(mut owed: OwedRelease) {
    let bytes = std::mem::take(&mut owed.bytes);
    let outcome = crate::exception::catch_thrown(|| owed.run(false));
    if bytes != 0 {
        crate::gc::gc_note_external_side_free(bytes as usize);
    }
    if let Err(error) = outcome {
        crate::node_submodules::diagnostics::schedule_uncaught(
            crate::node_submodules::diagnostics::UncaughtError::Caught(error),
        );
    }
}

/// Run up to [`OWED_RELEASE_BATCH`] queued releases of `kind`, oldest first.
/// A release may allocate, collect and so queue more; they join the same
/// FIFOs. True when anything ran.
fn drain_releases_of(kind: ReleaseKind) -> bool {
    for ran in 0..OWED_RELEASE_BATCH {
        let next = DEFERRED_RELEASES.with(|queue| queue.of(kind).borrow_mut().pop_front());
        let Some(owed) = next else {
            return ran != 0;
        };
        match kind {
            ReleaseKind::Leaf => unsafe { owed.run(true) },
            ReleaseKind::Foreign => unsafe { run_queued_foreign(owed) },
        }
    }
    true
}

/// Run a batch of the queued LEAF releases ([`ReleaseKind::Leaf`]): legal at
/// every service point outside a collection and outside an allocation,
/// whatever frame is above (an allocation slow path a runtime function
/// entered, an external birth). The caller re-arms for a remainder. True when
/// anything ran.
pub(crate) fn drain_leaf_releases() -> bool {
    drain_releases_of(ReleaseKind::Leaf)
}

/// Run a batch of the queued FOREIGN releases ([`ReleaseKind::Foreign`]).
///
/// RULE (R-RELEASE-FREE): a foreign release is arbitrary native code, so when
/// it runs no frame above it holds a borrow, a lock or a half-made update of
/// state the release can reach. The callers are the points that hold by
/// construction: the precise safepoint (the outermost microtask boundary, the
/// event-loop turn, a compiled loop poll, a runtime loop's declared
/// safepoint), the host's precise safepoint, an explicit `gc()`, and the
/// allocation slow path compiled code enters itself
/// (`js_inline_arena_slow_alloc`, whose caller is compiled code by its
/// symbol), and the two points before native code that can create a handle
/// (R-RELEASE-ENTRY: `js_gc_native_entry`, whose only caller is compiled code,
/// and `gc::value_call_point`, the call of a native function value). An allocation slow path or an external birth reached from a
/// runtime function is NOT one: it runs leaf releases only.
pub(crate) fn drain_foreign_releases() -> bool {
    debug_assert!(
        crate::gc::foreign_release_point_is_free(),
        "R-RELEASE-FREE: a foreign native release ran inside an allocation, a \
         no-collect region or under a root lock"
    );
    #[cfg(test)]
    assert_eq!(
        crate::arena::arena_borrow_depth(),
        0,
        "R-RELEASE-FREE: a foreign native release ran under an open arena borrow"
    );
    drain_releases_of(ReleaseKind::Foreign)
}

/// Fixtures (sabotage): foreign releases with no claim about the frame above.
#[cfg(test)]
pub(crate) fn test_drain_foreign_releases_anywhere() -> bool {
    drain_releases_of(ReleaseKind::Foreign)
}

/// Run a batch of each kind. Only from a point where a foreign release may run
/// (see [`drain_foreign_releases`]), never inside a collection or a no-collect
/// region. A remainder re-arms the poll. True when anything ran.
pub(crate) fn drain_deferred_releases() -> bool {
    let foreign = drain_foreign_releases();
    let leaf = drain_leaf_releases();
    if deferred_releases_pending() {
        crate::gc::arm_precise_safepoint();
    }
    foreign || leaf
}

/// Run every foreign release this thread owes or still holds: the queued ones,
/// then those of its live cells, oldest first. Called where the thread's JS is
/// over and its state is whole: the natural end of the program's thread
/// (`js_gc_release_current_thread_collection_side_allocations`) and of a worker
/// (`agent::retire_agent`). A thread-local destructor is no such point: which
/// other thread-locals still exist there is unspecified, and a foreign release
/// may use any of them. `process.exit()` runs none, as in Node.
///
/// A release may create handles, so it repeats until none is left.
pub(crate) fn release_thread_handles() {
    loop {
        while drain_foreign_releases() {}
        // Taken out of the registry first: a release may allocate.
        let live = crate::gc::live_native_handles();
        let mut ran = false;
        for handle in live {
            // Only queued here: nothing runs, allocates or collects between the
            // listing and the last cell of it.
            if unsafe { (*handle).finalized != 0 || cell_release_kind(handle) == ReleaseKind::Leaf }
            {
                continue;
            }
            let _ = unsafe {
                release_once_with(handle, |owed| {
                    if owed.finalizer.is_some() {
                        DEFERRED_RELEASES.with(|queue| queue.foreign.borrow_mut().push_back(owed));
                    }
                })
            };
            ran = true;
        }
        if !ran {
            break;
        }
    }
    // No microtask boundary follows: an error a release threw is printed.
    crate::node_submodules::diagnostics::print_left_uncaught();
}

/// Whether this thread still owes queued releases.
pub(crate) fn deferred_releases_pending() -> bool {
    leaf_releases_pending() || foreign_releases_pending()
}

/// Whether this thread still owes queued leaf releases.
pub(crate) fn leaf_releases_pending() -> bool {
    DEFERRED_RELEASES.with(|queue| !queue.leaf.borrow().is_empty())
}

/// Whether this thread still owes queued foreign releases.
pub(crate) fn foreign_releases_pending() -> bool {
    DEFERRED_RELEASES.with(|queue| !queue.foreign.borrow().is_empty())
}

#[cfg(test)]
pub(crate) fn deferred_release_count() -> usize {
    DEFERRED_RELEASES.with(|queue| queue.leaf.borrow().len() + queue.foreign.borrow().len())
}

/// Detach the cell's resource at most once and hand its [`OwedRelease`] to
/// `run`: run in place (explicit release, thread teardown) or queued by a
/// collection ([`finalize_native_handle_for_gc`]).
unsafe fn release_once_with(
    handle: *mut NativeHandleHeader,
    run: impl FnOnce(OwedRelease),
) -> bool {
    if handle.is_null() || (*handle).finalized != 0 {
        return false;
    }
    #[cfg(test)]
    PAYLOAD_FINALIZED.fetch_add(1, Ordering::SeqCst);
    #[cfg(feature = "native-payload-test-census")]
    crate::native_payload::test_census::finalized((*handle).type_id, (*handle).refs);
    #[cfg(test)]
    let sabotage = crate::native_payload::callback_sabotage("finalized");
    #[cfg(not(test))]
    let sabotage = false;
    if !sabotage {
        (*handle).finalized = 1;
    }
    let drop_fn = cell_drop_fn(handle);
    let should_finalize = (*handle).ownership == OWNERSHIP_OWNED
        && !(*handle).resource_ptr.is_null()
        && drop_fn.is_some();
    #[cfg(feature = "native-payload-test-census")]
    if should_finalize {
        crate::native_payload::test_census::dropped((*handle).type_id);
    }
    run(OwedRelease {
        finalizer: if should_finalize { drop_fn } else { None },
        resource: (*handle).resource_ptr,
        bytes: std::mem::take(&mut (*handle).external_bytes),
        kind: cell_release_kind(handle),
    });
    (*handle).finalized = 1;
    (*handle).resource_ptr = ptr::null_mut();
    (*handle).ownership = OWNERSHIP_NULL;
    should_finalize
}

/// The function that frees the cell's resource: the C finalizer of a plain
/// handle, or the `drop` of a Rust payload's [`PayloadVTable`] (the cell's
/// `finalizer` word names the family's static vtable when the
/// [`VTABLE_WORD`](crate::native_payload::VTABLE_WORD) flag is set).
///
/// [`PayloadVTable`]: crate::native_payload::PayloadVTable
#[inline]
pub(crate) unsafe fn cell_drop_fn(
    handle: *const NativeHandleHeader,
) -> Option<NativeHandleFinalizer> {
    let word = (*handle).finalizer;
    if word.is_null() {
        return None;
    }
    if (*handle).flags & crate::native_payload::VTABLE_WORD != 0 {
        return Some((*(word as *const crate::native_payload::PayloadVTable)).drop);
    }
    Some(std::mem::transmute::<*mut c_void, NativeHandleFinalizer>(
        word,
    ))
}

/// The kind of the cell's release: what its payload type stated
/// (`PayloadVTable::release`), and foreign for the bare C finalizer of a plain
/// handle, which is code this runtime cannot read.
#[inline]
unsafe fn cell_release_kind(handle: *const NativeHandleHeader) -> ReleaseKind {
    match cell_vtable(handle) {
        Some(vtable) => vtable.release,
        None => ReleaseKind::Foreign,
    }
}

/// The static vtable of a Rust-payload cell (`None` for a plain handle).
#[inline]
pub(crate) unsafe fn cell_vtable(
    handle: *const NativeHandleHeader,
) -> Option<&'static crate::native_payload::PayloadVTable> {
    if (*handle).flags & crate::native_payload::VTABLE_WORD == 0 || (*handle).finalizer.is_null() {
        return None;
    }
    Some(&*((*handle).finalizer as *const crate::native_payload::PayloadVTable))
}

/// Create an OWNED handle cell for a Rust payload (#11919 P0).
///
/// `vtable` is the payload type's static [`PayloadVTable`]: its `drop` frees
/// `resource_ptr` once per install (on release, at the sweep that finds the
/// cell dead, or at thread teardown, whichever comes first), and its `stream`
/// hooks, when present, are how the runtime's stream machinery reaches the
/// payload's codec. The cell's `finalizer` word names the vtable (no growth).
///
/// [`PayloadVTable`]: crate::native_payload::PayloadVTable
/// The cell starts with no external bytes: the owner reports them with
/// [`native_handle_set_external_bytes`] once the cell is reachable, because
/// that report can start a collection. The cell is bound to the creating
/// thread.
pub(crate) unsafe fn native_handle_new_rust_payload(
    resource_ptr: *mut c_void,
    type_id: u64,
    vtable: &'static crate::native_payload::PayloadVTable,
    debug_name: &str,
    callbacks: bool,
) -> *mut NativeHandleHeader {
    runtime_main_thread_id();
    let word = vtable as *const crate::native_payload::PayloadVTable as *mut c_void;
    let value = native_handle_new(
        resource_ptr as i64,
        HandleSpec {
            type_id: type_id as i64,
            ownership: OWNERSHIP_OWNED,
            nullable: 0,
            thread_affinity: THREAD_CREATOR as i32,
            finalizer: word,
            debug_name_ptr: debug_name.as_ptr(),
            debug_name_len: debug_name.len() as i64,
        },
        callbacks,
        #[cfg(feature = "native-host-wasm")]
        crate::native_wasm_v2::owned_resource::permits(type_id, vtable, callbacks),
    );
    let cell = crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<NativeHandleHeader>()
        as *mut NativeHandleHeader;
    // alloc_closed has no resource yet, but retains its eventual vtable.
    (*cell).finalizer = word;
    (*cell).flags |= crate::native_payload::VTABLE_WORD;
    cell
}

/// State the native bytes a live Rust payload holds (at creation, or after a
/// buffer grew or was released). No-op on a finalized cell. Growth is
/// reported through `gc_note_external_side_alloc`, which can start a
/// collection: the cell must be reachable when this is called.
pub(crate) unsafe fn native_handle_set_external_bytes(
    handle: *mut NativeHandleHeader,
    bytes: usize,
) {
    if handle.is_null() || (*handle).finalized != 0 || (*handle).resource_ptr.is_null() {
        return;
    }
    let old = (*handle).external_bytes as usize;
    (*handle).external_bytes = bytes as u64;
    if bytes > old {
        crate::gc::gc_note_external_side_alloc(bytes - old);
        // Scan targets: the cell is reachable (this function's contract).
        crate::gc::external_birth_point();
    } else if old > bytes {
        crate::gc::gc_note_external_side_free(old - bytes);
    }
}

/// The resource pointer of a live Rust-payload cell of `type_id` owned by the
/// calling thread, or null (wrong type, already finalized, or another thread).
#[inline]
pub(crate) unsafe fn native_handle_rust_payload_ptr(
    handle: *mut NativeHandleHeader,
    type_id: u64,
) -> *mut c_void {
    if handle.is_null()
        || (*handle).magic != NATIVE_HANDLE_MAGIC
        || (*handle).type_id != type_id
        || (*handle).finalized != 0
        || (*handle).flags & crate::native_payload::CLOSING != 0
    {
        return ptr::null_mut();
    }
    if (*handle).creator_thread_id != current_thread_id() {
        throw_type_error("Native handle used from the wrong thread");
    }
    (*handle).resource_ptr
}

/// Non-throwing trampoline check. The caller guarantees the cell is alive.
#[inline]
pub(crate) unsafe fn rust_payload_ptr_on_owner_thread(
    handle: *mut NativeHandleHeader,
) -> *mut c_void {
    if handle.is_null()
        || (*handle).magic != NATIVE_HANDLE_MAGIC
        || (*handle).finalized != 0
        || (*handle).creator_thread_id != current_thread_id()
        || (*handle).flags & crate::native_payload::CLOSING != 0
    {
        return ptr::null_mut();
    }
    (*handle).resource_ptr
}

/// Release the installed Rust payload, keeping the cell and owner edge alive.
/// Destruction callbacks see CLOSING throughout the drop thunk.
/// The caller validates the creator thread and defers release while busy.
pub(crate) unsafe fn native_handle_release_rust_payload(handle: *mut NativeHandleHeader) -> bool {
    if handle.is_null()
        || (*handle).magic != NATIVE_HANDLE_MAGIC
        || (*handle).finalized != 0
        || (*handle).resource_ptr.is_null()
    {
        return false;
    }
    // Sabotage: leave the payload (and its buffers) to the sweep's drop.
    #[cfg(test)]
    if std::env::var("PERRY_TEST_PAYLOAD_BUFFER_SABOTAGE").as_deref() == Ok("release_on_drop_only")
    {
        return true;
    }
    (*handle).flags |= crate::native_payload::CLOSING;
    if (*handle).ownership == OWNERSHIP_OWNED
        && let Some(finalizer) = cell_drop_fn(handle)
    {
        #[cfg(feature = "native-payload-test-census")]
        crate::native_payload::test_census::dropped((*handle).type_id);
        finalizer((*handle).resource_ptr, ptr::null_mut());
    }
    (*handle).resource_ptr = ptr::null_mut();
    (*handle).ownership = OWNERSHIP_NULL;
    let bytes = std::mem::take(&mut (*handle).external_bytes);
    if bytes != 0 {
        crate::gc::gc_note_external_side_free(bytes as usize);
    }
    (*handle).flags &= !crate::native_payload::CLOSING;
    true
}

/// Install into a validated CLOSED cell. No allocation or owner store.
pub(crate) unsafe fn native_handle_attach_rust_payload(
    handle: *mut NativeHandleHeader,
    resource: *mut c_void,
) {
    debug_assert_eq!((*handle).finalized, 0);
    debug_assert!((*handle).resource_ptr.is_null());
    debug_assert_eq!((*handle).flags & crate::native_payload::CLOSING, 0);
    (*handle).resource_ptr = resource;
    (*handle).ownership = OWNERSHIP_OWNED;
}

/// Thread teardown: run a dying thread's handle finalizers without touching
/// the collector's pacing counters (they are thread-locals in destruction).
/// The malloc state's `Drop` calls it for the leaf cells it frees
/// ([`finalize_leaf_handle_at_teardown`]); foreign ones were released at the
/// thread's end point ([`release_thread_handles`]).
pub(crate) unsafe fn finalize_native_handle_at_teardown(handle: *mut NativeHandleHeader) {
    if !handle.is_null() && (*handle).magic == NATIVE_HANDLE_MAGIC {
        let _ = finalize_once_with(handle, false);
    }
}

/// [`finalize_native_handle_at_teardown`] from a thread-local destructor: a
/// leaf release touches no thread-local, a foreign one may, so its resource
/// stays.
pub(crate) unsafe fn finalize_leaf_handle_at_teardown(handle: *mut NativeHandleHeader) {
    if !handle.is_null()
        && (*handle).magic == NATIVE_HANDLE_MAGIC
        && cell_release_kind(handle) == ReleaseKind::Leaf
    {
        finalize_native_handle_at_teardown(handle);
    }
}

unsafe fn validate_thread(handle: *const NativeHandleHeader) {
    match (*handle).thread_affinity {
        THREAD_ANY => {}
        THREAD_MAIN => {
            if current_thread_id() != runtime_main_thread_id() {
                throw_type_error("Native handle used from the wrong thread");
            }
        }
        THREAD_CREATOR => {
            if current_thread_id() != (*handle).creator_thread_id {
                throw_type_error("Native handle used from the wrong thread");
            }
        }
        _ => throw_type_error("Native handle has invalid thread affinity"),
    }
}

/// Mark the current runtime thread as the main thread for `thread: "main"`
/// validation. The first native-handle operation also initializes this lazily.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_handle_mark_main_thread() {
    let current = current_thread_id();
    let _ = MAIN_THREAD_ID.compare_exchange(0, current, Ordering::AcqRel, Ordering::Acquire);
}

/// Stable FNV-1a type id for codegen and native tests.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_handle_type_id(type_name_ptr: *const u8, type_name_len: usize) -> i64 {
    type_id_from_parts(type_name_ptr, type_name_len) as i64
}

/// Wrap an owned raw native resource pointer in an opaque Perry JS value.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_handle_new_owned(
    resource_ptr: i64,
    type_id: i64,
    nullable: i32,
    thread_affinity: i32,
    finalizer: *mut c_void,
    debug_name_ptr: *const u8,
    debug_name_len: i64,
) -> f64 {
    runtime_main_thread_id();
    unsafe {
        native_handle_new(
            resource_ptr,
            HandleSpec {
                type_id,
                ownership: OWNERSHIP_OWNED,
                nullable,
                thread_affinity,
                finalizer,
                debug_name_ptr,
                debug_name_len,
            },
            false,
            #[cfg(feature = "native-host-wasm")]
            false,
        )
    }
}

/// Wrap a borrowed raw native resource pointer in an opaque Perry JS value.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_handle_new_borrowed(
    resource_ptr: i64,
    type_id: i64,
    nullable: i32,
    thread_affinity: i32,
    debug_name_ptr: *const u8,
    debug_name_len: i64,
) -> f64 {
    runtime_main_thread_id();
    unsafe {
        native_handle_new(
            resource_ptr,
            HandleSpec {
                type_id,
                ownership: OWNERSHIP_BORROWED,
                nullable,
                thread_affinity,
                finalizer: ptr::null_mut(),
                debug_name_ptr,
                debug_name_len,
            },
            false,
            #[cfg(feature = "native-host-wasm")]
            false,
        )
    }
}

/// `js_native_handle_unwrap` for a borrowed handle that only its creator's
/// thread may use, which is every native object. A program passes the same
/// few objects with every call: after the first one only what can change
/// since, or differs between two uses, is looked at.
#[inline]
pub(crate) fn unwrap_created_here(value: f64, expected_type_id: i64) -> i64 {
    let js_value = crate::value::JSValue::from_bits(value.to_bits());
    if js_value.is_pointer() {
        let handle = js_value.as_pointer::<NativeHandleHeader>();
        if known_handles::holds_created_here(handle as usize) {
            // SAFETY: an entry leaves before its cell is freed.
            unsafe {
                if (*handle).type_id == expected_type_id as u64
                    && (*handle).finalized == 0
                    && (*handle).ownership != OWNERSHIP_NULL
                {
                    return (*handle).resource_ptr as i64;
                }
            }
        }
    }
    unwrap_created_here_slow(value, expected_type_id)
}

#[inline(never)]
fn unwrap_created_here_slow(value: f64, expected_type_id: i64) -> i64 {
    let address = js_native_handle_unwrap(
        value,
        expected_type_id,
        0,
        OWNERSHIP_BORROWED.into(),
        THREAD_CREATOR.into(),
    );
    // It is a handle, and this is its creator's thread, or that had thrown.
    let handle = crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>();
    known_handles::mark_created_here(handle as usize);
    address
}

/// Validate and unwrap a native handle argument to its raw resource pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_handle_unwrap(
    value: f64,
    expected_type_id: i64,
    nullable: i32,
    required_ownership: i32,
    thread_affinity: i32,
) -> i64 {
    runtime_main_thread_id();
    unsafe {
        let handle = handle_from_value(value);
        if handle.is_null() {
            throw_type_error("Expected a Perry native handle");
        }
        if (*handle).type_id != expected_type_id as u64 {
            throw_type_error("Native handle type mismatch");
        }
        if (*handle).finalized != 0 {
            throw_type_error("Native handle has been disposed");
        }
        let expected_thread = match thread_affinity as u8 {
            THREAD_MAIN => THREAD_MAIN,
            THREAD_CREATOR => THREAD_CREATOR,
            _ => THREAD_ANY,
        };
        if expected_thread != (*handle).thread_affinity {
            throw_type_error("Native handle thread-affinity mismatch");
        }
        validate_thread(handle);
        if (*handle).ownership == OWNERSHIP_NULL {
            if nullable != 0 && (*handle).nullable != 0 {
                return 0;
            }
            throw_type_error("Native handle is null");
        }
        match required_ownership as u8 {
            OWNERSHIP_OWNED if (*handle).ownership != OWNERSHIP_OWNED => {
                throw_type_error("Native handle ownership mismatch");
            }
            OWNERSHIP_BORROWED
                if (*handle).ownership != OWNERSHIP_BORROWED
                    && (*handle).ownership != OWNERSHIP_OWNED =>
            {
                throw_type_error("Native handle ownership mismatch");
            }
            OWNERSHIP_NULL => {}
            _ => {}
        }
        (*handle).resource_ptr as i64
    }
}

/// Explicitly dispose a native handle. Used by tests and future explicit
/// resource-management surfaces.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_handle_dispose(value: f64) -> i32 {
    unsafe {
        let handle = handle_from_value(value);
        if handle.is_null() {
            return 0;
        }
        if (*handle).finalized == 0
            && !crate::pheap::cmark::sabotaged2(crate::pheap::cmark::S2_DISPOSESILENT)
        {
            // SATB: a finalized cell names nothing any more, for the marker of a cycle too,
            // and the program may have taken what it named before the marker came. Only here:
            // the collector finalizes dead cells, and a thread that ends has no cycle.
            crate::gc::satb_pre_store(std::ptr::addr_of!((*handle).owner) as *const u64);
            if let Some(slot) = crate::native_payload::callback_slot_address(handle) {
                crate::gc::satb_pre_store(slot);
            }
        }
        if finalize_once(handle) {
            1
        } else {
            (*handle).finalized = 1;
            (*handle).resource_ptr = ptr::null_mut();
            (*handle).ownership = OWNERSHIP_NULL;
            0
        }
    }
}

/// Unit tests: the slot of the owner.
#[cfg(test)]
pub(crate) fn owner_slot_in_tests(handle: f64) -> *mut u64 {
    unsafe { std::ptr::addr_of_mut!((*handle_from_value(handle)).owner) as *mut u64 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The teardown-diagnostics gate must block every thread except the
    /// recorded owner — the unrecorded arm waving workers through is exactly
    /// how a TLS-dead worker ends up printing (and panicking) at process exit.
    /// Runs the whole protocol on ONE spawned thread so it cannot disturb, or
    /// be disturbed by, another test having recorded an owner already.
    #[test]
    fn the_diagnostics_owner_gate_blocks_other_threads() {
        let recorded_before = MAIN_OS_THREAD_ID.load(Ordering::Acquire);
        if recorded_before == 0 {
            record_diagnostics_owner_thread();
        }
        let owner = MAIN_OS_THREAD_ID.load(Ordering::Acquire);
        assert_ne!(owner, 0, "recording must set the owner word");
        if owner == current_os_thread_id() {
            assert!(
                is_main_thread_or_unrecorded(),
                "the owner itself must pass the gate"
            );
        }
        let other = std::thread::spawn(is_main_thread_or_unrecorded)
            .join()
            .expect("gate thread panicked");
        assert!(
            !other,
            "a non-owner thread must be blocked once an owner is recorded"
        );
        // Second capture must not steal ownership.
        let owner_after = {
            std::thread::spawn(|| {
                record_diagnostics_owner_thread();
            })
            .join()
            .expect("recorder thread panicked");
            MAIN_OS_THREAD_ID.load(Ordering::Acquire)
        };
        assert_eq!(
            owner, owner_after,
            "first recorder wins; later calls are no-ops"
        );
    }
    use std::sync::atomic::{AtomicUsize, Ordering};

    static FINALIZER_CALLS: AtomicUsize = AtomicUsize::new(0);
    static NULL_FINALIZER_CALLS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn count_finalizer(_resource: *mut c_void, _hint: *mut c_void) {
        FINALIZER_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    unsafe extern "C" fn count_null_finalizer(_resource: *mut c_void, _hint: *mut c_void) {
        NULL_FINALIZER_CALLS.fetch_add(1, Ordering::SeqCst);
    }

    fn catch_runtime_throw(f: impl FnOnce()) -> bool {
        crate::exception::catch_js_throw(f).is_err()
    }

    fn type_id(name: &str) -> i64 {
        js_native_handle_type_id(name.as_ptr(), name.len())
    }

    fn borrowed(ptr: i64, name: &str) -> f64 {
        js_native_handle_new_borrowed(
            ptr,
            type_id(name),
            0,
            THREAD_ANY as i32,
            name.as_ptr(),
            name.len() as i64,
        )
    }

    #[test]
    fn numeric_and_non_handle_values_fail_unwrap() {
        assert!(catch_runtime_throw(|| {
            js_native_handle_unwrap(
                42.0,
                type_id("Thing"),
                0,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            );
        }));
        let object = crate::object::js_object_alloc(0, 0);
        let boxed = crate::value::js_nanbox_pointer(object as i64);
        assert!(catch_runtime_throw(|| {
            js_native_handle_unwrap(
                boxed,
                type_id("Thing"),
                0,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            );
        }));
        let forged = crate::value::js_nanbox_pointer(0x1234_5678);
        assert!(catch_runtime_throw(|| {
            js_native_handle_unwrap(
                forged,
                type_id("Thing"),
                0,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            );
        }));
    }

    /// #7531: the OLD guard was a bare magnitude floor
    /// (`GC_HEADER_SIZE + 0x1000` = 0x1008). Every one of these handle-band
    /// boundaries sits above that floor, so the old `handle_from_value`
    /// would have proceeded past it to `handle.sub(GC_HEADER_SIZE)` —
    /// unmapped low memory, SIGSEGV on Linux. Reaching the assertion at all
    /// (no crash) is half the test; the other half is that the value is
    /// rejected as a native handle rather than misclassified.
    #[test]
    fn handle_band_boundaries_fail_unwrap_without_dereferencing() {
        use crate::value::addr_class;
        const OLD_FLOOR: usize = 0x1008;
        let probes = [
            addr_class::COMMON_HANDLE_BAND_END,
            addr_class::FETCH_HANDLE_BAND_START,
            addr_class::FETCH_HANDLE_BAND_END,
            addr_class::UI_STATE_ID_BAND_START,
            addr_class::HANDLE_BAND_MAX - 1,
        ];
        for addr in probes {
            assert!(
                addr >= OLD_FLOOR,
                "{addr:#x} must be at/above the old floor to prove the gap"
            );
            let boxed = crate::value::js_nanbox_pointer(addr as i64);
            assert!(
                catch_runtime_throw(|| {
                    js_native_handle_unwrap(
                        boxed,
                        type_id("Thing"),
                        0,
                        OWNERSHIP_BORROWED as i32,
                        THREAD_ANY as i32,
                    );
                }),
                "{addr:#x} must not unwrap as a native handle"
            );
        }
    }

    /// Unwrapping remembers the cell; freeing it makes the next proof search
    /// again, so a new tenant of the address is never taken for the old one.
    fn created_here(ptr: i64, name: &str) -> f64 {
        js_native_handle_new_borrowed(
            ptr,
            type_id(name),
            0,
            THREAD_CREATOR as i32,
            name.as_ptr(),
            name.len() as i64,
        )
    }

    /// What the short way for a handle seen before still has to refuse.
    #[test]
    fn a_handle_known_to_be_created_here_is_still_checked() {
        let value = created_here(0x1234, "A");
        let cell = crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize;
        assert!(!known_handles::holds_created_here(cell));
        for _ in 0..2 {
            assert_eq!(unwrap_created_here(value, type_id("A")), 0x1234);
            assert!(known_handles::holds_created_here(cell));
            assert!(known_handles::holds(cell));
        }
        assert!(catch_runtime_throw(|| {
            unwrap_created_here(value, type_id("B"));
        }));
        // Another thread knows nothing of it.
        let (bits, expected) = (value.to_bits(), type_id("A"));
        let refused = std::thread::spawn(move || {
            catch_runtime_throw(|| {
                unwrap_created_here(f64::from_bits(bits), expected);
            })
        });
        assert!(refused.join().expect("thread join"));
        js_native_handle_dispose(value);
        assert!(catch_runtime_throw(|| {
            unwrap_created_here(value, type_id("A"));
        }));
        unsafe { finalize_native_handle_for_gc(cell as *mut NativeHandleHeader) };
        assert!(!known_handles::holds_created_here(cell));
        assert!(!known_handles::holds(cell));
    }

    /// `resource` is the test's `(handle, whether its use was refused)`.
    unsafe extern "C" fn use_the_handle_again(resource: *mut c_void, _hint: *mut c_void) {
        let state = resource.cast::<(f64, bool)>();
        let value = unsafe { (*state).0 };
        let refused = catch_runtime_throw(|| {
            unwrap_created_here(value, type_id("A"));
        });
        unsafe { (*state).1 = refused };
    }

    /// While its finalizer runs, a handle still has its resource and owner,
    /// but it is disposed already: the short way must refuse it too.
    #[test]
    fn a_handle_known_to_be_created_here_is_refused_in_its_own_finalizer() {
        let mut state = (0.0, false);
        let resource = &raw mut state;
        let value = js_native_handle_new_owned(
            resource as i64,
            type_id("A"),
            0,
            THREAD_CREATOR as i32,
            use_the_handle_again as *mut c_void,
            "A".as_ptr(),
            1,
        );
        unsafe { (*resource).0 = value };
        assert_eq!(unwrap_created_here(value, type_id("A")), resource as i64);
        assert_eq!(js_native_handle_dispose(value), 1);
        assert!(unsafe { (*resource).1 });
    }

    /// Only a handle that asks for its creator's thread takes the short way.
    #[test]
    fn a_handle_for_any_thread_is_never_known_as_created_here() {
        let value = borrowed(0x1234, "A");
        let cell = crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize;
        assert!(catch_runtime_throw(|| {
            unwrap_created_here(value, type_id("A"));
        }));
        assert!(!known_handles::holds_created_here(cell));
        for value in [0.0, 7.5, f64::from_bits(crate::value::TAG_NULL)] {
            assert!(catch_runtime_throw(|| {
                unwrap_created_here(value, type_id("A"));
            }));
        }
    }

    #[test]
    fn a_freed_handle_is_no_longer_known() {
        let value = borrowed(0x1234, "A");
        let cell = crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize;
        assert!(!known_handles::holds(cell));
        let unwrap = || {
            js_native_handle_unwrap(
                value,
                type_id("A"),
                0,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            )
        };
        assert_eq!((unwrap(), unwrap()), (0x1234, 0x1234));
        assert!(known_handles::holds(cell));
        unsafe { finalize_native_handle_for_gc(cell as *mut NativeHandleHeader) };
        assert!(!known_handles::holds(cell));
    }

    #[test]
    fn wrong_handle_type_fails_unwrap() {
        let value = borrowed(0x1234, "A");
        assert!(catch_runtime_throw(|| {
            js_native_handle_unwrap(
                value,
                type_id("B"),
                0,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            );
        }));
    }

    #[test]
    fn owned_finalizer_runs_once_across_dispose_and_gc() {
        FINALIZER_CALLS.store(0, Ordering::SeqCst);
        let value = js_native_handle_new_owned(
            0x1234,
            type_id("Owned"),
            0,
            THREAD_ANY as i32,
            count_finalizer as *mut c_void,
            b"Owned".as_ptr(),
            5,
        );
        assert_eq!(js_native_handle_dispose(value), 1);
        assert_eq!(js_native_handle_dispose(value), 0);
        unsafe {
            let handle = handle_from_value(value);
            finalize_native_handle_for_gc(handle);
        }
        assert_eq!(FINALIZER_CALLS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn borrowed_and_null_handles_never_run_finalizers() {
        NULL_FINALIZER_CALLS.store(0, Ordering::SeqCst);
        let borrowed = js_native_handle_new_borrowed(
            0x1234,
            type_id("Borrowed"),
            0,
            THREAD_ANY as i32,
            b"Borrowed".as_ptr(),
            8,
        );
        assert_eq!(js_native_handle_dispose(borrowed), 0);
        let null_owned = js_native_handle_new_owned(
            0,
            type_id("Nullable"),
            1,
            THREAD_ANY as i32,
            count_null_finalizer as *mut c_void,
            b"Nullable".as_ptr(),
            8,
        );
        unsafe {
            finalize_native_handle_for_gc(handle_from_value(null_owned));
        }
        assert_eq!(NULL_FINALIZER_CALLS.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn nullable_descriptors_unwrap_null_to_zero() {
        let value = js_native_handle_new_borrowed(
            0,
            type_id("Maybe"),
            1,
            THREAD_ANY as i32,
            b"Maybe".as_ptr(),
            5,
        );
        assert_eq!(
            js_native_handle_unwrap(
                value,
                type_id("Maybe"),
                1,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            ),
            0
        );
        assert!(catch_runtime_throw(|| {
            js_native_handle_unwrap(
                value,
                type_id("Maybe"),
                0,
                OWNERSHIP_BORROWED as i32,
                THREAD_ANY as i32,
            );
        }));
    }

    #[test]
    fn handle_payload_has_an_optional_owner_edge() {
        let value = borrowed(0x1234, "Leaf");
        unsafe {
            let handle = handle_from_value(value);
            let gc =
                (handle as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            assert_eq!((*gc).obj_type, crate::gc::GC_TYPE_NATIVE_HANDLE);
            assert!(!crate::gc::gc_type_is_pointer_free((*gc).obj_type));
            assert_eq!((*handle).owner, 0);
            assert_eq!((*handle).flags & crate::native_payload::CALLBACK_STORAGE, 0);
            assert_eq!(std::mem::size_of::<NativeHandleHeader>(), CELL_SIZE);
            assert!(!crate::gc::gc_type_is_movable((*gc).obj_type));
        }
    }

    #[test]
    fn thread_affinity_rejects_wrong_thread() {
        let value = js_native_handle_new_borrowed(
            0x1234,
            type_id("Threaded"),
            0,
            THREAD_CREATOR as i32,
            b"Threaded".as_ptr(),
            8,
        );
        let bits = value.to_bits();
        let expected = type_id("Threaded");
        let joined = std::thread::spawn(move || {
            let value = f64::from_bits(bits);
            catch_runtime_throw(|| {
                js_native_handle_unwrap(
                    value,
                    expected,
                    0,
                    OWNERSHIP_BORROWED as i32,
                    THREAD_CREATOR as i32,
                );
            })
        })
        .join()
        .expect("thread join");
        assert!(joined);
    }
}
