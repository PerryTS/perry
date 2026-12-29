//! Full-heap trace scope shared by weak/ephemeron-style runtime owners.
//!
//! Minors cannot infer whether an old owner is live because they deliberately
//! do not trace the whole old generation. Runtime registries which become weak
//! only for a full trace use this scope to distinguish those collections from
//! non-copying minors without coupling their lifetime rules to one another.

use std::cell::Cell;
use std::ffi::c_void;

crate::perry_thread_local! {
    static FULL_TRACE_ACTIVE: Cell<bool> = const { Cell::new(false) };
    /// A handle registry asked for a trace and none has begun since. A trace
    /// already running does not answer it: that one keeps the ids retired
    /// during it.
    static HANDLE_TRACE_OWED: Cell<bool> = const { Cell::new(false) };
    /// The collection that starts a full marking cycle is tracing: a handle
    /// word it meets is noted for the cycle's end (`pheap::cmark::note_id`).
    static NOTE_IDS: Cell<bool> = const { Cell::new(false) };
}

/// The starting collection of a marking cycle begins (`true`) or ends.
pub(crate) fn note_handle_ids(on: bool) {
    NOTE_IDS.with(|note| note.set(on));
}
/// A handle provider is registered on this thread: a full trace owes it words.
pub(crate) fn has_handle_provider() -> bool {
    FETCH_TRACE.with(Cell::get).is_some() || POOL_TRACE.with(Cell::get).is_some()
}
/// The word names a Fetch handle or a shared-pool handle, boxed or raw.
#[inline(always)]
pub(crate) fn is_provider_word(bits: u64) -> bool {
    is_fetch_handle_word(bits) || is_pool_handle_word(bits)
}

pub(crate) fn begin_full_trace() {
    FULL_TRACE_ACTIVE.with(|active| {
        assert!(!active.replace(true), "full trace already active");
    });
    HANDLE_TRACE_OWED.with(|owed| owed.set(false));
    // The prototype identity words emit their carrier edge once per trace.
    crate::object::shapes::note_full_trace_begin();
    if let Some(hook) = FETCH_TRACE.with(Cell::get) {
        FETCH_TRACE_ARMED.with(|armed| armed.set(true));
        (hook.phase)(0);
    }
    // Armed only when the provider has something to decide this trace, so a
    // program that never parked a reclaimable id pays nothing per word.
    if let Some(hook) = POOL_TRACE.with(Cell::get)
        && (hook.phase)(0)
    {
        POOL_TRACE_ARMED.with(|armed| armed.set(true));
    }
}

pub(crate) fn finish_full_trace() {
    if FETCH_TRACE_ARMED.with(|armed| armed.replace(false))
        && let Some(hook) = FETCH_TRACE.with(Cell::get)
    {
        (hook.phase)(1);
    }
    if POOL_TRACE_ARMED.with(|armed| armed.replace(false))
        && let Some(hook) = POOL_TRACE.with(Cell::get)
    {
        (hook.phase)(1);
    }
    FULL_TRACE_ACTIVE.with(|active| {
        assert!(active.replace(false), "no full trace active");
    });
}

#[inline(always)]
pub(crate) fn full_trace_active() -> bool {
    FULL_TRACE_ACTIVE.with(Cell::get)
}

/// Run a diagnostic heap walk with the full-trace flag down. The walk uses the
/// collector's own slot enumeration, which in a full trace notes every receiver
/// it reaches as a shape carrier. A verifier walk is not a trace: it also visits
/// objects born after the snapshot, which the trace never reaches, and its notes
/// would keep their descriptors alive past the post-trace prune it is checking.
#[cfg(any(test, perry_check_contracts))]
pub(super) fn outside_full_trace<R>(walk: impl FnOnce() -> R) -> R {
    let active = FULL_TRACE_ACTIVE.with(|active| active.replace(false));
    let result = walk();
    FULL_TRACE_ACTIVE.with(|flag| flag.set(active));
    result
}

// Provider callbacks use only C ABI data so separately linked stdlib images
// participate in the host collector, just like mutable-root scanners.
// Provider edges are JSValue words; the callback never accepts bare addresses.
type Mark = extern "C" fn(u64, *mut c_void);
type Observe = extern "C" fn(u64, Mark, *mut c_void) -> bool;
#[derive(Clone, Copy)]
struct FetchTrace {
    phase: extern "C" fn(u32),
    observe: Observe,
    /// The verdict of a running trace on a word of the band: does the id it
    /// names stay? Weak and ephemeron keys ask, so the trace that releases an
    /// id also deletes every weak entry keyed by it.
    is_live: extern "C" fn(u64) -> bool,
}
crate::perry_thread_local! {
    static FETCH_TRACE: Cell<Option<FetchTrace>> = const { Cell::new(None) };
    /// True between `begin_full_trace` and its finish/abort when a Fetch
    /// provider was registered at the start: the one flag the per-value
    /// tracing paths read.
    static FETCH_TRACE_ARMED: Cell<bool> = const { Cell::new(false) };
}

/// Install this thread's Fetch handle trace provider. The stdlib calls it
/// once per mutator thread, before that thread's first handle exists.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ffi_gc_register_fetch_trace(
    phase: extern "C" fn(u32),
    observe: Observe,
    is_live: extern "C" fn(u64) -> bool,
) {
    let hook = FetchTrace {
        phase,
        observe,
        is_live,
    };
    FETCH_TRACE.with(|slot| slot.set(Some(hook)));
}

/// The shared native-handle pool's weak-owner provider (#11453): the band
/// `[1, COMMON_HANDLE_BAND_END)` that perry-ffi and the stdlib common registry
/// allocate from. `phase(0)` returns whether this trace must observe words;
/// `phase(1)` finishes, `phase(2)` aborts. The provider decides, per id it
/// parked, whether any traced word named it.
#[derive(Clone, Copy)]
struct PoolTrace {
    phase: extern "C" fn(u32) -> bool,
    observe: Observe,
}
crate::perry_thread_local! {
    static POOL_TRACE: Cell<Option<PoolTrace>> = const { Cell::new(None) };
    static POOL_TRACE_ARMED: Cell<bool> = const { Cell::new(false) };
}

/// Install this thread's shared-pool handle trace provider (#11453). Called
/// once per mutator thread before that thread parks its first reclaimable id.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ffi_gc_register_pool_handle_trace(
    phase: extern "C" fn(u32) -> bool,
    observe: Observe,
) {
    POOL_TRACE.with(|hook| hook.set(Some(PoolTrace { phase, observe })));
}

crate::perry_thread_local! {
    /// The pool provider's answer for a handle-band word during an armed full
    /// trace: does a word naming this id keep it (not parked, parked young,
    /// or reached by this trace)? Weak and ephemeron keys ask it, so the trace
    /// that releases an id also deletes every weak entry keyed by it.
    static POOL_LIVENESS: Cell<Option<extern "C" fn(u64) -> bool>> = const { Cell::new(None) };
}

/// Install this thread's shared-pool liveness predicate (see
/// [`POOL_LIVENESS`]), beside its [`perry_ffi_gc_register_pool_handle_trace`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_ffi_gc_register_pool_handle_liveness(is_live: extern "C" fn(u64) -> bool) {
    POOL_LIVENESS.with(|hook| hook.set(Some(is_live)));
}

/// A weak or ephemeron key that is a boxed handle (`HANDLE_TAG` or
/// `POINTER_TAG` over an id of the shared pool, the Fetch band or the stream band) has no
/// heap object to be marked: `Some(dead)` gives the verdict of the provider
/// that owns the id. Outside an armed trace no id can be released, so the key
/// is live. `None` for every other word.
pub(crate) fn handle_key_is_dead(bits: u64) -> Option<bool> {
    if !matches!(bits >> 48, 0xFFF9 | 0x7FFD) {
        return None;
    }
    if is_fetch_handle_word(bits) {
        let hook = FETCH_TRACE.with(Cell::get);
        return Some(
            FETCH_TRACE_ARMED.with(Cell::get) && hook.is_some_and(|hook| !(hook.is_live)(bits)),
        );
    }
    if !is_pool_handle_word(bits) {
        return None;
    }
    if !POOL_TRACE_ARMED.with(Cell::get) {
        return Some(false);
    }
    Some(
        POOL_LIVENESS
            .with(Cell::get)
            .is_some_and(|is_live| !is_live(bits)),
    )
}

/// Whether the calling thread is a mutator: it initialized its collector, so
/// its full traces can decide the handle ids it parks.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ffi_gc_thread_is_mutator() -> bool {
    super::thread_gc_initialized()
}

/// Whether a traced word must be offered to [`observe_handle`]: a proxy, a
/// Fetch, or a shared-pool handle trace is running on this thread.
#[inline]
pub(crate) fn handle_trace_active() -> bool {
    FETCH_TRACE_ARMED.with(Cell::get)
        || POOL_TRACE_ARMED.with(Cell::get)
        || NOTE_IDS.with(Cell::get)
}

/// Shared shape storage is private key/attribute metadata, never a JS array.
/// Its words are heap edges, short strings, holes or tagged scalar attributes;
/// no producer publishes proxy, Fetch or pool ids there. Child objects retain
/// their own observer gates independently of this source-word contract.
#[inline(always)]
pub(super) unsafe fn object_words_may_name_handles(header: *const super::GcHeader) -> bool {
    if crate::gc_type_is_not_array!((*header).obj_type)
        || (*header).gc_flags & super::GC_FLAG_SHAPE_SHARED == 0
    {
        return true;
    }
    #[cfg(any(test, debug_assertions))]
    if (*header).gc_flags & super::GC_FLAG_FORWARDED == 0 {
        let array = (header as *const u8)
            .add(super::GC_HEADER_SIZE)
            .cast::<crate::array::ArrayHeader>();
        let count = (*array).length as usize + crate::array::array_front_offset(array);
        assert!(
            super::GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>() + count * 8
                <= (*header).size as usize
        );
        let slots = array.add(1).cast::<u64>();
        for i in 0..count {
            let bits = *slots.add(i);
            let proxy = bits & crate::value::TAG_MASK == crate::value::POINTER_TAG
                && crate::value::addr_class::is_proxy_cell(
                    (bits & crate::value::POINTER_MASK) as usize,
                );
            assert!(
                !proxy && !is_fetch_handle_word(bits) && !is_pool_handle_word(bits),
                "shared shape storage contains a foreign handle id"
            );
        }
    }
    false
}

/// Fetch and Web Streams handles are tagged or raw ids inside their bands. Pure
/// arithmetic, so ordinary heap pointers never pay for the thread-local read
/// and cross-crate indirect call below.
#[inline(always)]
fn is_fetch_handle_word(bits: u64) -> bool {
    let id = match bits >> 48 {
        0xFFF9 | 0x7FFD => bits & crate::value::POINTER_MASK,
        0 => bits,
        _ => return false,
    };
    crate::value::addr_class::is_fetch_handle_band(id as usize)
        || crate::value::addr_class::is_stream_id_band(id as usize)
}

/// Shared-pool handles: POINTER_TAG-boxed or raw ids in `[1, 0x40000)`.
#[inline(always)]
fn is_pool_handle_word(bits: u64) -> bool {
    let id = match bits >> 48 {
        0xFFF9 | 0x7FFD => bits & crate::value::POINTER_MASK,
        0 => bits,
        _ => return false,
    };
    crate::value::addr_class::is_common_handle_band(id as usize)
}

pub(crate) fn observe_handle(bits: u64, valid_ptrs: &super::ValidPointerSet) -> bool {
    if NOTE_IDS.with(Cell::get) {
        // The young collection goes on as if nobody had asked.
        if is_provider_word(bits) {
            crate::pheap::cmark::note_id(bits);
        }
        return false;
    }
    if is_fetch_handle_word(bits) {
        return observe_fetch_handle(bits, valid_ptrs);
    }
    is_pool_handle_word(bits) && observe_pool_handle(bits, valid_ptrs)
}

#[inline(never)]
fn observe_pool_handle(bits: u64, valid_ptrs: &super::ValidPointerSet) -> bool {
    if !POOL_TRACE_ARMED.with(Cell::get) {
        return false;
    }
    extern "C" fn mark(bits: u64, ctx: *mut c_void) {
        let valid_ptrs = unsafe { &*(ctx as *const super::ValidPointerSet) };
        super::mark_precise_root(super::PreciseRoot::JSValue(bits), valid_ptrs);
    }
    POOL_TRACE.with(|hook| match hook.get() {
        Some(hook) => (hook.observe)(bits, mark, valid_ptrs as *const _ as *mut c_void),
        None => false,
    })
}

#[inline(never)]
fn observe_fetch_handle(bits: u64, valid_ptrs: &super::ValidPointerSet) -> bool {
    if !FETCH_TRACE_ARMED.with(Cell::get) {
        return false;
    }
    extern "C" fn mark(bits: u64, ctx: *mut c_void) {
        let valid_ptrs = unsafe { &*(ctx as *const super::ValidPointerSet) };
        super::mark_precise_root(super::PreciseRoot::JSValue(bits), valid_ptrs);
    }
    FETCH_TRACE.with(|hook| match hook.get() {
        Some(hook) => (hook.observe)(bits, mark, valid_ptrs as *const _ as *mut c_void),
        None => false,
    })
}

pub(crate) fn abort_full_trace() {
    let armed = FETCH_TRACE_ARMED
        .try_with(|armed| armed.replace(false))
        .unwrap_or(false);
    if armed {
        let _ = FETCH_TRACE.try_with(|hook| {
            if let Some(hook) = hook.get() {
                (hook.phase)(2);
            }
        });
    }
    let pool_armed = POOL_TRACE_ARMED
        .try_with(|armed| armed.replace(false))
        .unwrap_or(false);
    if pool_armed {
        let _ = POOL_TRACE.try_with(|hook| {
            if let Some(hook) = hook.get() {
                (hook.phase)(2);
            }
        });
    }
    if FULL_TRACE_ACTIVE
        .try_with(|active| active.replace(false))
        .unwrap_or(false)
    {
        crate::object::shapes::clear_carried_notes_after_abort();
    }
}

/// Query whether a mutable-root scan is the weak-owner marking phase.
///
/// # Safety
/// `ctx` must be the live visitor context passed to a mutable-root scanner.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_ffi_gc_root_visitor_is_full_mark(ctx: *mut c_void) -> bool {
    full_trace_active() && (&*(ctx as *const super::RuntimeRootVisitor<'_>)).is_mark_phase()
}

/// Native registry pressure requests a full trace at the next safe poll;
/// allocating a numeric handle itself must never collect under table locks.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ffi_gc_request_handle_collection() {
    HANDLE_TRACE_OWED.with(|owed| owed.set(true));
    arm_handle_collection();
}

/// Scan targets: runs a handle trace the registries owe
/// ([`perry_ffi_gc_request_handle_collection`]). A payload in a handle table is
/// no cell, so a loop that creates such objects enters no allocation slow path,
/// and its compiled code holds no poll: the table would grow until its ids run
/// out. Every registration therefore passes here first, before it takes a
/// registry lock and before the new id exists. The payload being registered is
/// still the caller's: a value it names is in the frames the scan reads, or the
/// caller has rooted it, exactly as across a cell allocation. A caller that
/// holds the only copy of a value in native heap memory (a `Vec`, a map) must
/// root it. Off a mutator thread nothing is ever owed.
/// A seeded schedule (`gc::schedule`) treats every registration as a candidate.
/// Precise targets: nothing; their compiled poll serves the request.
#[inline]
pub fn handle_birth_point() {
    if HANDLE_TRACE_OWED.with(Cell::get) || super::schedule::gc_schedule_enabled() {
        handle_birth_slow();
    }
}

#[cold]
#[inline(never)]
fn handle_birth_slow() {
    // The schedule is process-wide; a thread without a collector has no heap.
    if crate::pheap::scan::any_point() && super::thread_gc_initialized() {
        super::evaluate_at_external_birth();
    }
}

/// [`handle_birth_point`] for `perry_ffi`, whose registry holds the handles of
/// the extension crates.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ffi_gc_handle_birth_point() {
    handle_birth_point();
}

/// A finished full cleared the pending flag. Arm it again for a request that
/// arrived while the full ran, or the registry waits for a trace forever.
pub(super) fn rearm_owed_handle_collection() {
    if HANDLE_TRACE_OWED.with(Cell::get) {
        arm_handle_collection();
    }
}

fn arm_handle_collection() {
    super::policy::GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(true));
    super::policy::set_safepoint_pending(true);
}

// Experimental adapter admission: provider callbacks require a separate host
// mark/ephemeron adapter and must never run against standalone ValidPointerSet.
#[cfg(feature = "external-gc")]
pub(super) fn external_foundation_begin() {
    assert!(
        FETCH_TRACE.with(Cell::get).is_none() && POOL_TRACE.with(Cell::get).is_none(),
        "external-GC foundation: native handle trace providers are not ported"
    );
    begin_full_trace();
}

#[cfg(feature = "external-gc")]
pub(super) fn external_foundation_supported() -> bool {
    FETCH_TRACE.with(Cell::get).is_none() && POOL_TRACE.with(Cell::get).is_none()
}
