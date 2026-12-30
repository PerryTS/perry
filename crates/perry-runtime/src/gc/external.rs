//! EXPERIMENTAL ordinary-value external-GC foundation, not the renderer port.
//! Host callbacks own stable allocations and honor suppression. Descriptor
//! callbacks run synchronously on the mutator, in one ABI3 trace epoch.
//! Concurrent tracing must defer to the mutator; payloads do not move.
//! Deliberately rejects unsupported native/weak/exotic kinds and native IDs.
use super::*;
use std::cell::Cell;
use std::ffi::c_void;
#[path = "external_weak.rs"]
mod weak_collections;
pub(crate) use weak_collections::{host_weak_key_is_valid, immortal_weak_key};
#[path = "external_array.rs"]
mod array_growth;
#[path = "external_root_attribution.rs"]
mod root_attribution;
pub(crate) use array_growth::{host_array_growth_prepare, host_array_growth_transfer};
#[path = "external_bytes.rs"]
mod external_bytes;
#[cfg(test)]
#[path = "external_host_for_tests.rs"]
pub(crate) mod test_host;
pub(crate) use external_bytes::host_note_external_bytes;
#[cfg(test)]
pub(crate) use external_bytes::{HostExternalBytesV1, perry_gc_set_host_external_bytes_v1};
type EdgeCallback = unsafe extern "C" fn(*mut c_void, usize);
type SuppressionCallback = unsafe extern "C" fn(u32);
struct RootContext {
    context: *mut c_void,
    visit: EdgeCallback,
}
extern "C" fn ffi_root(value: f64, context: *mut c_void) {
    let root = unsafe { &mut *context.cast::<RootContext>() };
    unsafe { emit_nanbox(value.to_bits(), root.context, root.visit) };
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostGC {
    /// 2: ordinary tracing; 3: additionally implements bulk ephemeron v2 and
    /// clears all traced weak storage before ABI3 post-trace/sweeping.
    pub version: u32,
    pub size: u32,
    pub allocate: unsafe extern "C" fn(usize, usize, u8) -> *mut u8,
    pub reallocate: unsafe extern "C" fn(*mut u8, usize) -> *mut u8,
    pub collect: unsafe extern "C" fn() -> u64,
    pub owns_payload: unsafe extern "C" fn(usize) -> u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(std::mem::size_of::<HostGC>() == 40);
    assert!(std::mem::align_of::<HostGC>() == 8);
    assert!(std::mem::offset_of!(HostGC, allocate) == 8);
    assert!(std::mem::offset_of!(HostGC, owns_payload) == 32);
};
/// The host table and the post-trace liveness query share one thread-local:
/// value classification needs both, and on Mach-O every thread-local access
/// is a `_tlv_get_addr` call (PerryCode startup profile, 2026-11-28).
pub(crate) struct HostState {
    pub(crate) host: Cell<Option<HostGC>>,
    pub(crate) query: Cell<Option<(*mut c_void, LivenessQuery)>>,
}
crate::perry_thread_local! {
    pub(crate) static STATE: HostState = const { HostState { host: Cell::new(None), query: Cell::new(None) } };
    static TRACING: Cell<bool> = const { Cell::new(false) };
    static EPOCH: Cell<u64> = const { Cell::new(0) };
    static PHASE: Cell<u8> = const { Cell::new(0) };
    static SUPPRESSION: Cell<Option<SuppressionCallback>> = const { Cell::new(None) };
}
/// [`host_header`] plus whether a host is active, from one thread-local read.
pub(crate) enum HostClass {
    /// The host owns `addr` (or the liveness query attributes it).
    Header(std::ptr::NonNull<GcHeader>),
    /// The post-trace liveness query is active and does not attribute `addr`.
    Unattributed,
    /// No liveness query; the host does not own `addr`.
    NotOwned,
}
#[inline]
pub(crate) fn host_classify(addr: usize) -> Option<HostClass> {
    STATE.with(|s| {
        let host = s.host.get()?;
        let attributable = match s.query.get() {
            Some((context, query)) => match unsafe { query(context, addr) } {
                1 | 2 => true,
                _ => return Some(HostClass::Unattributed),
            },
            None => unsafe { (host.owns_payload)(addr) == 1 },
        };
        if !attributable || addr < GC_HEADER_SIZE {
            return Some(if s.query.get().is_some() {
                HostClass::Unattributed
            } else {
                HostClass::NotOwned
            });
        }
        std::ptr::NonNull::new((addr - GC_HEADER_SIZE) as *mut GcHeader).map(HostClass::Header)
    })
}
pub(crate) fn host_active() -> bool {
    STATE.with(|h| h.host.get().is_some())
}
/// Version 3 additionally promises the bulk WeakStorage ephemeron protocol.
pub(crate) fn host_weak_collections_enabled() -> bool {
    STATE.with(|h| h.host.get().is_some_and(|host| host.version == 3))
}
pub(crate) fn host_owns_payload(addr: usize) -> bool {
    STATE
        .with(|h| h.host.get())
        .is_some_and(|host| unsafe { (host.owns_payload)(addr) == 1 })
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_set_host_suppression_callback(
    callback: Option<SuppressionCallback>,
) -> u32 {
    if !host_active() || gc_is_suppressed() {
        return 0;
    }
    SUPPRESSION.with(|s| {
        if callback.is_some() && s.get().is_some() {
            return 0;
        }
        s.set(callback);
        1
    })
}
pub(super) fn collection_suppression_changed() {
    SUPPRESSION.with(|s| {
        if let Some(callback) = s.get() {
            unsafe { callback(u32::from(gc_is_suppressed())) }
        }
    });
}
fn host() -> HostGC {
    STATE.with(|h| h.host.get()).expect("no external GC host")
}
fn supported(kind: u8) -> bool {
    matches!(
        kind,
        GC_TYPE_ARRAY
            | GC_TYPE_OBJECT
            | GC_TYPE_STRING
            // A symbol's description is an ordinary strong edge in both host versions.
            | GC_TYPE_SYMBOL
            | GC_TYPE_CLOSURE
            | GC_TYPE_BIGINT
            | GC_TYPE_ERROR
            | GC_TYPE_PROMISE
            | GC_TYPE_ASYNC_SNAPSHOT
            | GC_TYPE_ASYNC_RESOURCE_STATE
            | GC_TYPE_OBJECT_META
            // Main's ordinary object-owned typed key/value storage. The
            // existing Overflow descriptor visits keys and non-SLOT_REF
            // values; ObjectMeta.overflow is its strong owner edge.
            | GC_TYPE_OVERFLOW
            | GC_TYPE_BOX
            | GC_TYPE_I32_BOX
            | GC_TYPE_BOOL_BOX
            | GC_TYPE_SCOPE
    ) || (cfg!(feature = "native-host-wasm") && kind == GC_TYPE_NATIVE_HANDLE)
        || (cfg!(feature = "native-host-objects")
        // Current collection headers own GC stores and ObjectMeta edges. Store
        // growth publishes a fresh allocation under the existing suppression
        // callback; no relocation or general host realloc is enabled here.
        && matches!(
            kind,
            GC_TYPE_MAP | GC_TYPE_SET | GC_TYPE_MAP_STORE | GC_TYPE_SET_STORE | GC_TYPE_DATE_CELL
                // ProxyEntry has an audited fixed rewrite descriptor for its
                // target/handler values and property bag. Keep Proxy host-GC
                // admission behind the existing native-host-objects feature.
                | GC_TYPE_PROXY
                | GC_TYPE_BUFFER_UINT8ARRAY | GC_TYPE_BUFFER_ARRAY_BUFFER
                // Exact view brands: Uint8Array view, .buffer alias view and
                // DataView view. All three share the view cell descriptor
                // (one traced `link` to the owning store).
                | 0x60 | 0x6e | 0x6d
                // The other typed-array element brands (Uint8Clamped..BigUint64)
                // and their views: the same BufferHeader cell and descriptors as
                // Uint8Array (0x40) / its view (0x60); the brand is the type byte.
                | 0x41..=0x4b | 0x61..=0x6b
        ))
        || (cfg!(feature = "regex-engine")
        // The program cell's lazy-automaton storage is a pointer-free leaf
        // (offsets only) reached through the cell's one traced edge, which
        // the RegexProgram rewrite descriptor visits.
        && matches!(kind, GC_TYPE_REGEXP | GC_TYPE_REGEX_PROGRAM | crate::gc::GC_TYPE_REGEX_CACHE))
        || (host_weak_collections_enabled() && kind == GC_TYPE_WEAK_STORAGE)
}
/// Internal runtime polls do not expose the standalone collector's progress
/// protocol. Under the admitted atomic cppgc policy the host owns pressure and
/// there is no Perry incremental debt to service. Keep the caller's root and
/// cancellation hooks intact, and reject managed execution during tracing.
pub(super) fn host_runtime_safepoint_poll() -> bool {
    if !host_active() {
        return false;
    }
    host_precise_safepoint();
    true
}

/// All generated-loop and runtime polls enter the same guarded service. A
/// blocked poll leaves pressure armed for the next actual precise safepoint.
pub(super) fn host_precise_safepoint() -> bool {
    assert!(host_active());
    assert!(
        !TRACING.with(Cell::get)
            && PHASE.with(Cell::get) != 1
            && STATE.with(|s| s.query.get()).is_none(),
        "runtime safepoint during host trace"
    );
    if !super::policy::host_precise_safepoint_allowed() {
        return false;
    }
    let collected = super::policy::run_request_owed_to_safepoint();
    // Native drops the host finalizer deferred run here, outside every
    // no-collect region. With external bytes installed, service() below
    // clears the pending word the finalizer or a hook window armed; a
    // remainder keeps it armed.
    if (crate::native_handle::drain_deferred_releases() || collected)
        && !crate::native_handle::deferred_releases_pending()
        && !external_bytes::is_installed()
    {
        super::set_safepoint_pending(false);
    }
    external_bytes::service();
    true
}

fn require_supported(kind: u8) {
    assert!(
        supported(kind),
        "external-GC foundation: unsupported allocation kind {kind}"
    );
}
fn reject_handle(bits: u64) {
    assert_ne!(
        bits & crate::value::TAG_MASK,
        crate::value::HANDLE_TAG,
        "external-GC foundation: native HANDLE_TAG adapter is not ported"
    );
    if bits & crate::value::TAG_MASK == crate::value::POINTER_TAG {
        assert!(
            !crate::value::addr_class::is_small_handle(
                (bits & crate::value::POINTER_MASK) as usize
            ),
            "external-GC foundation: legacy native IDs are not heap pointers"
        );
    }
}
unsafe fn emit_nanbox(bits: u64, ctx: *mut c_void, visit: EdgeCallback) {
    reject_handle(bits);
    if let Some(word) = decode_nanboxed_root_word(bits) {
        visit(ctx, word.addr());
    }
}
/// Fresh application thread only; no prior managed allocation may remain.
/// Host must supply zeroed payload, an aligned 8-byte prefix, and exact lookup.
/// EXPERIMENTAL opt-in is intentionally separate from a shipping feature flag.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_set_host(table: *const HostGC) -> u32 {
    if gc_is_suppressed() || TRACING.with(Cell::get) || PHASE.with(Cell::get) == 1 {
        return 0;
    }
    if table.is_null() {
        if !external_bytes::reset_if_quiescent() {
            return 0;
        }
        if host_active() {
            crate::object::class_value::reset_native_class_value_directory();
            crate::string::reset_native_program_atom_directory();
        }
        array_growth::reset();
        SUPPRESSION.with(|s| s.set(None));
        STATE.with(|h| h.host.set(None));
        EPOCH.with(|e| e.set(0));
        PHASE.with(|p| p.set(0));
        return 1;
    }
    if host_active()
        || !crate::object::class_value::native_class_value_directory_is_empty()
        || !crate::string::native_program_atom_directory_is_empty()
        || !matches!((*table).version, 2 | 3)
        || (*table).size as usize != std::mem::size_of::<HostGC>()
        || std::env::var_os("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION").as_deref()
            != Some(std::ffi::OsStr::new("1"))
    {
        return 0;
    }
    // Build current RS4GC map index before host tracing forbids allocations.
    roots::ensure_stack_maps_built();
    STATE.with(|h| h.host.set(Some(*table)));
    1
}
/// A birth on the host heap. `birth` is the header kind, optionally with
/// [`HOST_BIRTH_NO_REALM`]: the host receives the byte as given, the header
/// gets the kind alone.
pub(crate) fn host_allocate(size: usize, align: usize, birth: u8) -> Option<*mut u8> {
    if !host_active() {
        return None;
    }
    let kind = birth & GC_TYPE_MAX;
    require_supported(kind);
    assert!(
        !external_bytes::callback_active(),
        "managed birth during external-byte callback"
    );
    if is_byte_family_type(kind) {
        assert!(
            external_bytes::is_installed(),
            "native byte storage requires host external-byte accounting"
        );
    }
    assert!(
        !TRACING.with(Cell::get) && PHASE.with(Cell::get) != 1,
        "allocation during host trace"
    );
    let size_word = gc_header_size_word(size.checked_add(GC_HEADER_SIZE).unwrap());
    let payload = unsafe { (host().allocate)(size, align.max(8), birth) };
    assert!(!payload.is_null());
    assert_eq!(payload as usize % align.max(8), 0);
    unsafe {
        let header = header_from_user_ptr(payload);
        (*header).obj_type = kind;
        (*header).gc_flags = 0;
        (*header)._reserved = 0;
        // A host Array inherits its creation realm's `%Array.prototype%`.
        // While the thread's one published realm has bound the thread realm's
        // Array row, that row IS this array's default prototype: it is born on
        // the default chain, as off host. Otherwise (realm under
        // construction, withdrawn, or no Array exotic published) the per-array
        // guards must follow the creation realm's chain for holes.
        #[cfg(feature = "native-host-objects")]
        if crate::gc_type_is_array!(kind)
            && !crate::object::builtin_proto_host::host_array_default_is_the_cell()
        {
            (*header)._reserved |= GC_ARRAY_CUSTOM_PROTO;
        }
        (*header).size = size_word;
    }
    Some(payload)
}
pub(crate) fn host_reallocate(payload: *mut u8, size: usize) -> Option<*mut u8> {
    if !host_active() {
        return None;
    }
    assert!(
        !external_bytes::callback_active(),
        "managed reallocation during external-byte callback"
    );
    assert!(!TRACING.with(Cell::get) && PHASE.with(Cell::get) != 1);
    assert_eq!(unsafe { (host().owns_payload)(payload as usize) }, 1);
    let old = unsafe { &*header_from_user_ptr(payload) };
    require_supported(old.obj_type);
    gc_header_size_word(size.checked_add(GC_HEADER_SIZE).unwrap());
    let _heap_change =
        super::heap_generation::HeapChange::begin(super::heap_generation::HeapChangeKind::Realloc);
    if old.obj_type == GC_TYPE_STRING {
        // The callback may move this string. Invalidate weak identities before
        // either its old address or its contents can change, as gc_realloc does.
        crate::string::discard_weak_interns();
    }
    let updated = unsafe { (host().reallocate)(payload, size) };
    assert!(!updated.is_null());
    // The host narrows supported reallocation kinds. Existing allocations
    // remain collector-owned and must survive while outstanding aliases live.
    // Array growth installs its forwarding stub in the upstream array helper;
    // this callback does not establish a generalized relocation contract.
    Some(updated)
}
pub(crate) fn host_collect() -> Option<GcCollectOutcome> {
    if !host_active() {
        return None;
    }
    assert!(
        !external_bytes::bookkeeping_active(),
        "collection during external-byte bookkeeping"
    );
    assert!(
        !gc_is_suppressed() && !TRACING.with(Cell::get) && PHASE.with(Cell::get) != 1,
        "collector reentry during host trace"
    );
    roots::ensure_stack_maps_built();
    let before = EPOCH.with(Cell::get);
    let freed_bytes = unsafe { (host().collect)() };
    assert!(
        EPOCH.with(Cell::get) > before && PHASE.with(Cell::get) == 2,
        "host collection returned without successful ABI3 post-trace"
    );
    Some(GcCollectOutcome {
        freed_bytes,
        malloc_swept: false,
        trace: None,
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_host_collection_suppressed() -> u32 {
    u32::from(gc_is_suppressed())
}
/// Host validates candidates against its exact live allocation registry before
/// dereferencing. This callback deliberately enumerates candidates, not owners.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_visit_object_edges(
    payload: *mut u8,
    ctx: *mut c_void,
    visit: EdgeCallback,
) {
    assert!(host_active());
    assert!(
        PHASE.with(Cell::get) == 1 && super::full_trace::full_trace_active(),
        "host tracing requires an active ABI3 epoch"
    );
    assert_eq!((host().owns_payload)(payload as usize), 1);
    let header = header_from_user_ptr(payload);
    require_supported((*header).obj_type);
    #[cfg(feature = "native-host-wasm")]
    if (*header).obj_type == GC_TYPE_NATIVE_HANDLE {
        assert!(
            crate::native_wasm_v2::owned_resource::current_generation(payload.cast()).is_some()
        );
    }
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        visit(ctx, forwarding_address(header) as usize);
        return;
    }
    // The version-3 bulk adapter owns the conditional pairs. The ordinary
    // rewrite descriptor intentionally visits both key/value for relocation,
    // so using it here would incorrectly strengthen every weak association.
    if (*header).obj_type == GC_TYPE_WEAK_STORAGE {
        return;
    }
    // A WeakRef / finalization record's weak slots are the adapter's too
    // (`perry_gc_visit_weak_collection_v2`); a v2 host traces them strongly.
    let weak_holder =
        host_weak_collections_enabled() && crate::weakref::is_weak_holder_header(header);
    // Main's descriptor includes ArrayHeader.named, ClosureHeader.props/info
    // metadata, ObjectMeta.arguments, shape children, and raw pointer widths.
    // No old owner-keyed arguments/symbol pruning is copied into this module.
    visit_gc_rewrite_slots::<{ cfg!(test) }>(header, |slot| {
        if weak_holder && crate::weakref::is_weak_target_trace_slot(header, slot.slot) {
            return;
        }
        let bits = slot.read();
        reject_handle(bits);
        // Heap descriptors still admit raw pointer fields. This mixed decoder
        // is NOT used for generated native/global JSValue slots below.
        if let Some(word) = decode_root_word(bits) {
            visit(ctx, word.addr());
        }
    });
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_visit_roots(ctx: *mut c_void, visit: EdgeCallback) {
    assert!(host_active());
    assert!(
        PHASE.with(Cell::get) == 1 && super::full_trace::full_trace_active(),
        "host tracing requires an active ABI3 epoch"
    );
    assert!(!TRACING.with(|t| t.replace(true)), "recursive root walk");
    use super::roots::*;
    // #30 diagnostics: with attribution on, every source reports through a
    // counting wrapper of the host's callback (root_attribution.rs).
    let mut counting =
        root_attribution::enabled().then(|| root_attribution::CountingContext::new(ctx, visit));
    let counting_ptr: *mut root_attribution::CountingContext = match counting.as_mut() {
        Some(counting) => counting as *mut root_attribution::CountingContext,
        None => std::ptr::null_mut(),
    };
    let (ctx, visit): (*mut c_void, EdgeCallback) = if counting_ptr.is_null() {
        (ctx, visit)
    } else {
        (counting_ptr.cast(), root_attribution::counting_visit)
    };
    let flush = |name: &'static str| {
        if !counting_ptr.is_null() {
            // SAFETY: `counting` outlives the walk and nothing else borrows it.
            unsafe { (*counting_ptr).flush(name) };
        }
    };
    // Uses main's RS4GC statepoint walk and current globals, never installs
    // a shadow backend or interprets a numeric JSValue as a raw address.
    // (`visit_mutable_root_slots` = these two, split here for attribution.)
    let mut visit_slot = |slot: MutableRootSlot| {
        let bits = slot.read();
        reject_handle(bits);
        if let Some(word) = slot.pointer_word(bits) {
            visit(ctx, word.addr());
        }
    };
    visit_shadow_stack_root_slots(&mut visit_slot);
    flush("stack");
    visit_global_root_slots(&mut visit_slot);
    flush("module_global_slots");
    let mut mark = |value: f64| emit_nanbox(value.to_bits(), ctx, visit);
    let scanners = MUTABLE_ROOT_SCANNERS.with(|s| s.borrow().len());
    let mut visitor = RuntimeRootVisitor::for_copy(&mut mark);
    // Canonical class functions live for this agent, like main's pinned class
    // values. External heaps retain their actual directory slots explicitly.
    crate::object::class_value::scan_native_class_value_roots(&mut visitor);
    flush("native_class_values");
    for index in 0..scanners {
        let (scanner, name) = MUTABLE_ROOT_SCANNERS.with(|s| {
            let entry = s
                .borrow()
                .get(index)
                .expect("mutable root scanner index within the length read above");
            (entry.scanner, entry.name)
        });
        scanner(&mut visitor);
        flush(name);
    }
    visit_ffi_mutable_registered_roots(&mut visitor);
    flush("ffi_mutable_scanners");
    let count = ROOT_SCANNERS.with(|s| s.borrow().len());
    for index in 0..count {
        let scanner = ROOT_SCANNERS.with(|s| s.borrow()[index]);
        scanner(&mut mark);
    }
    flush("copy_root_scanners");
    let mut root = RootContext {
        context: ctx,
        visit,
    };
    let count = FFI_ROOT_SCANNERS.with(|s| s.borrow().len());
    for index in 0..count {
        let scanner = FFI_ROOT_SCANNERS.with(|s| s.borrow()[index]);
        scanner(ffi_root, &mut root as *mut RootContext as *mut c_void);
    }
    flush("ffi_copy_root_scanners");
    if let Some(counting) = counting {
        counting.publish();
    }
    TRACING.with(|t| t.set(false));
}
/// Exactly once for a dead supported payload, before address reuse. This does
/// not free the host allocation and does not run any second collector.
///
/// Re-entrancy contract (ABI word [`perry_gc_host_finalize_reentrant_v1`]):
/// the host may call this at any host allocation, inside or outside a
/// no-collect region, and in any order with the reclaim of other objects of
/// the same cycle. It touches only the dead payload and address-keyed side
/// tables none of whose borrows spans a managed allocation; it never reaches
/// another heap object and runs no foreign code (a native handle's drop is
/// deferred to the next precise safepoint). See
/// `types::gc_type_finalize_host_payload`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_finalize_object(payload: *mut u8) {
    assert!(host_active());
    assert_eq!(
        PHASE.with(Cell::get),
        2,
        "finalization before successful host post-trace"
    );
    // The host finalizes only payloads it allocated through `allocate`, which
    // already admitted the kind (`host_allocate` -> `require_supported`): both
    // facts are the host contract, checked in debug builds only.
    debug_assert!(host_owns_payload(payload as usize));
    let kind = (*header_from_user_ptr(payload)).obj_type;
    debug_assert!(
        supported(kind),
        "external-GC foundation: unsupported finalize kind {kind}"
    );
    #[cfg(feature = "native-host-wasm")]
    if kind == GC_TYPE_NATIVE_HANDLE {
        assert!(
            crate::native_wasm_v2::owned_resource::current_generation(payload.cast()).is_some()
        );
    }
    layout_clear_for_ptr(payload as usize);
    // Same sequence as the old-generation sweep: the finalize hook also
    // clears the payload's dead-owner side tables (ErrorSideTables).
    super::types::gc_type_finalize_host_payload(kind, payload);
}

/// One-time ABI query (read once at heap registration): 1 = this runtime's
/// [`perry_gc_finalize_object`] keeps the re-entrancy contract, so the host
/// may leave a pending sweep pending when a no-collect region opens and let
/// finalizers run at allocations inside the region. A runtime without this
/// symbol makes no such promise.
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_host_finalize_reentrant_v1() -> u32 {
    1
}

/// ABI3 liveness queries are synchronous and never retained. Unknown is not dead.
pub(super) type LivenessQuery = unsafe extern "C" fn(*mut c_void, usize) -> u32;
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_host_trace_begin_v3(epoch: u64) -> u32 {
    if external_bytes::bookkeeping_active()
        || !host_active()
        || gc_is_suppressed()
        || TRACING.with(Cell::get)
        || PHASE.with(Cell::get) == 1
        || epoch == 0
        || epoch <= EPOCH.with(Cell::get)
        || !super::full_trace::external_foundation_supported()
    {
        return 0;
    }
    // The host pauses the mutator through marking; no managed callback can
    // publish a cached identity during the trace. Invalidate address-keyed
    // observers and weak string interns before any host reclaim, using the
    // same event as the standalone sweep. An immediate scope suffices also
    // when the host sweeps lazily or concurrently after the pause: every
    // reclaim still follows this invalidation, and an observation made after
    // the pause can only name an object that was live at the mark.
    {
        let _heap_change = super::heap_generation::HeapChange::begin(
            super::heap_generation::HeapChangeKind::Sweep,
        );
    }
    EPOCH.with(|e| e.set(epoch));
    PHASE.with(|p| p.set(1));
    super::full_trace::external_foundation_begin();
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_host_post_trace_v3(
    epoch: u64,
    context: *mut c_void,
    query: Option<LivenessQuery>,
) -> u32 {
    if !host_active()
        || PHASE.with(Cell::get) != 1
        || EPOCH.with(Cell::get) != epoch
        || gc_is_suppressed()
        || TRACING.with(Cell::get)
        || STATE.with(|s| s.query.get()).is_some()
    {
        return 0;
    }
    let Some(query) = query else {
        return 0;
    };
    // Failure leaves the epoch active. The host MUST stop sweeping and abort.
    STATE.with(|q| q.query.set(Some((context, query))));
    super::dead_owner::prune_dead_owner_side_tables_host_post_trace(context, query);
    STATE.with(|q| q.query.set(None));
    super::full_trace::finish_full_trace();
    super::cycle_malloc_trim::pay_restart_purge();
    PHASE.with(|p| p.set(2));
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_host_trace_abort_v3(epoch: u64) -> u32 {
    if !host_active()
        || PHASE.with(Cell::get) != 1
        || EPOCH.with(Cell::get) != epoch
        || TRACING.with(Cell::get)
        || STATE.with(|s| s.query.get()).is_some()
    {
        return 0;
    }
    super::full_trace::abort_full_trace();
    PHASE.with(|p| p.set(3));
    1
}

/// Only the current synchronous weak callback has final liveness information.
pub(crate) fn host_liveness(addr: usize) -> Option<u32> {
    STATE.with(|q| {
        q.query
            .get()
            .map(|(context, query)| match unsafe { query(context, addr) } {
                1 => 1,
                2 => 2,
                _ => 0,
            })
    })
}
pub(crate) fn host_header(addr: usize) -> Option<std::ptr::NonNull<GcHeader>> {
    match host_classify(addr)? {
        HostClass::Header(header) => Some(header),
        HostClass::Unattributed | HostClass::NotOwned => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    unsafe extern "C" fn allocate(_: usize, _: usize, _: u8) -> *mut u8 {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn collect() -> u64 {
        0
    }
    unsafe extern "C" fn owns(_: usize) -> u32 {
        0
    }
    unsafe extern "C" fn unknown(_: *mut c_void, _: usize) -> u32 {
        0
    }

    /// A regex program's lazy-automaton leaf is allocated on the first search
    /// that needs automaton states; under a host collector it must be admitted
    /// like its owning program cell.
    #[cfg(feature = "regex-engine")]
    #[test]
    fn external_foundation_admits_the_regex_automaton_leaf() {
        assert!(supported(GC_TYPE_REGEX_PROGRAM));
        assert!(supported(crate::gc::GC_TYPE_REGEX_CACHE));
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn external_foundation_admits_proxy_with_its_existing_fixed_descriptor() {
        assert!(supported(GC_TYPE_PROXY));
        assert_eq!(
            gc_type_rewrite_descriptor_kind(GC_TYPE_PROXY),
            GcRewriteDescriptorKind::Proxy
        );
    }

    #[cfg(feature = "native-host-objects")]
    #[test]
    fn external_foundation_admits_data_view_with_the_view_cell_descriptor() {
        let data_view = GC_TYPE_BUFFER_DATA_VIEW | crate::codegen_abi::BYTES_TYPE_VIEW;
        assert_eq!(data_view, 0x6d);
        assert!(supported(data_view));
        let u8_view = GC_TYPE_BUFFER_UINT8ARRAY | crate::codegen_abi::BYTES_TYPE_VIEW;
        assert!(supported(u8_view));
        // Same tracing as an admitted Uint8Array view: the owner edge only.
        assert_eq!(
            gc_type_rewrite_descriptor_kind(data_view),
            gc_type_rewrite_descriptor_kind(u8_view)
        );
        // Every typed-array element brand and its view share those descriptors.
        for brand in 1u8..=11 {
            let owned = GC_TYPE_BUFFER_UINT8ARRAY + brand;
            let view = owned | crate::codegen_abi::BYTES_TYPE_VIEW;
            assert!(supported(owned) && supported(view), "brand {brand}");
            assert_eq!(
                gc_type_rewrite_descriptor_kind(owned),
                gc_type_rewrite_descriptor_kind(GC_TYPE_BUFFER_UINT8ARRAY)
            );
            assert_eq!(
                gc_type_rewrite_descriptor_kind(view),
                gc_type_rewrite_descriptor_kind(u8_view)
            );
        }
        // Node Buffer (0x4c) is not a typed-array brand of the host foundation.
        assert!(!supported(crate::gc::GC_TYPE_BUFFER));
        // SharedArrayBuffer stays outside the single-GC host foundation.
        assert!(!supported(GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER));
    }

    #[test]
    fn abi3_epoch_rejects_duplicates_and_requires_posttrace() {
        assert!(!host_active());
        STATE.with(|h| {
            h.host.set(Some(HostGC {
                version: 2,
                size: std::mem::size_of::<HostGC>() as u32,
                allocate,
                reallocate,
                collect,
                owns_payload: owns,
            }))
        });
        assert_eq!(perry_gc_host_trace_begin_v3(0), 0);
        assert_eq!(perry_gc_host_trace_begin_v3(7), 1);
        assert_eq!(perry_gc_host_trace_begin_v3(8), 0);
        assert_eq!(perry_gc_host_trace_abort_v3(8), 0);
        assert_eq!(
            unsafe { perry_gc_host_post_trace_v3(7, std::ptr::null_mut(), None) },
            0
        );
        assert_eq!(PHASE.with(Cell::get), 1);
        assert_eq!(perry_gc_host_trace_abort_v3(7), 1);
        assert!(!super::super::full_trace::full_trace_active());
        assert_eq!(perry_gc_host_trace_begin_v3(7), 0);
        assert_eq!(perry_gc_host_trace_begin_v3(8), 1);
        assert_eq!(
            unsafe { perry_gc_host_post_trace_v3(8, std::ptr::null_mut(), Some(unknown)) },
            1
        );
        assert_eq!(PHASE.with(Cell::get), 2);
        assert!(!super::super::full_trace::full_trace_active());
        assert_eq!(
            unsafe { perry_gc_host_post_trace_v3(8, std::ptr::null_mut(), Some(unknown)) },
            0
        );
        assert!(STATE.with(|s| s.query.get()).is_none());
        STATE.with(|h| h.host.set(None));
        EPOCH.with(|e| e.set(0));
        PHASE.with(|p| p.set(0));
    }

    #[test]
    fn host_death_requires_exact_query_and_expected_kind() {
        #[repr(C)]
        struct Payload {
            header: GcHeader,
            word: u64,
        }
        let cell = Payload {
            header: GcHeader {
                obj_type: GC_TYPE_OBJECT,
                gc_flags: 0,
                _reserved: 0,
                size: 16,
            },
            word: 0,
        };
        let addr = &cell.word as *const u64 as usize;
        unsafe extern "C" fn dead(context: *mut c_void, addr: usize) -> u32 {
            if context as usize == addr { 2 } else { 0 }
        }
        unsafe extern "C" fn alive(_: *mut c_void, _: usize) -> u32 {
            1
        }
        let check = super::super::dead_owner::host_owner_is_dead;
        unsafe {
            assert!(check(addr as *mut c_void, dead, addr, Some(GC_TYPE_OBJECT)));
            assert!(!check(
                addr as *mut c_void,
                dead,
                addr,
                Some(GC_TYPE_STRING)
            ));
            assert!(!check(addr as *mut c_void, dead, usize::MAX - 15, None));
            assert!(!check(std::ptr::null_mut(), alive, usize::MAX - 15, None));
            assert!(!check(std::ptr::null_mut(), unknown, usize::MAX - 15, None));
        }
    }

    #[test]
    fn unknown_host_query_never_attributes_an_unmapped_header() {
        STATE.with(|q| q.query.set(Some((std::ptr::null_mut(), unknown))));
        assert!(host_header(usize::MAX - 15).is_none());
        assert_eq!(host_liveness(usize::MAX - 15), Some(0));
        STATE.with(|q| q.query.set(None));
    }
}
#[cfg(test)]
#[path = "external_finalize_tests.rs"]
mod finalize_tests;
