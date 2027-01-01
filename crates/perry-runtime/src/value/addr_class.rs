//! Centralized handle-vs-heap-pointer address classification.
//!
//! Perry NaN-boxes JS values; `POINTER_TAG` (0x7FFD) carries a 48-bit payload
//! that is USUALLY a heap pointer to a GC-managed allocation (8-byte
//! [`crate::gc::GcHeader`] at `addr - GC_HEADER_SIZE`), but several
//! subsystems smuggle small integer *registry handles* under the same tag.
//! Handles are NOT addresses: dereferencing one reads unmapped low memory and
//! segfaults on Linux (macOS mimalloc page retention masks the class — see
//! #4665, #4800). Runtime code therefore classifies a payload by MAGNITUDE
//! before any dereference. This module is the single owner of the band
//! boundaries and the classification predicates; do not re-type the literals
//! at call sites (the `scripts/check/addr_class_inventory.py` lint gate enforces
//! this).
//!
//! ## Band map (who owns which id range)
//!
//! | Range                  | Owner                                                            |
//! |------------------------|------------------------------------------------------------------|
//! | `0`                    | null / INVALID_HANDLE                                            |
//! | `[1, 0x40000)`         | perry-stdlib `common/handle.rs` registry (net.Socket, node:http, |
//! |                        | crypto, fastify, UI widgets, timers, …)                          |
//! | `[0x40000, 0xE0000)`   | Web Fetch family (Request/Response/Headers/Blob), perry-stdlib   |
//! |                        | `fetch/mod.rs` `FETCH_HANDLE_ID_{START,END}` (#3973/#3974/#4004) |
//! | `[0xE0000, 0xF0000)`   | `perry/ui` window ids (`perry_ui::window`)                       |
//! | `[0xF0000, 0x100000)`  | `perry/ui` state ids (`perry_ui::reactive`, `web_state`)         |
//! | `[0x100000, 0x200000)` | Web Streams ids (perry-stdlib `streams.rs`), `POINTER_TAG`-boxed |
//! |                        | like every other registry handle (#1545). A number is always a   |
//! |                        | Number; only the tag says "handle".                              |
//! | `>= 0x200000`          | plausible heap addresses (see [`is_valid_obj_ptr`] for the       |
//! |                        | platform heap floor/ceiling)                                     |
//!
//! The handle ceiling was established by #1843 (zlib handle deref'd as
//! heap object), #4004 (fetch handles moved to 0x40000), and #4800
//! (`is_builtin_iterator_class_id` used an 0x1008 floor and deref'd a Headers
//! handle on every hono response). All allocated sub-bands must stay below
//! [`HANDLE_BAND_MAX`]; perry-stdlib re-exports these constants and its unit
//! tests assert the containment.

use crate::gc::{GC_HEADER_SIZE, GcHeader};

/// Exclusive upper bound of the small-handle id space. Payloads below this are
/// registry handles (or null/garbage), never dereferenceable heap pointers.
/// Raising any sub-band past this value requires auditing every
/// `is_handle_band` caller.
pub const HANDLE_BAND_MAX: usize = 0x200000;
// Emitted receiver tests and the read miss front share this floor.
const _: () = assert!(HANDLE_BAND_MAX == perry_abi::RECEIVER_HANDLE_FLOOR);

/// Exclusive end of the generic perry-stdlib `common/handle.rs` registry band
/// (`[1, COMMON_HANDLE_BAND_END)`). The registry panics rather than allocate
/// into the fetch band above it.
pub const COMMON_HANDLE_BAND_END: usize = 0x40000;

/// Web Fetch handle band `[FETCH_HANDLE_BAND_START, FETCH_HANDLE_BAND_END)`,
/// owned by perry-stdlib `fetch/mod.rs` (#4004 moved it here, out of the
/// common registry's way).
pub const FETCH_HANDLE_BAND_START: usize = 0x40000;
pub const FETCH_HANDLE_BAND_END: usize = 0xE0000;

/// `perry/ui` window ids (`perry_ui::window`) and state ids (`perry_ui::reactive`, and
/// `web_state` on the web).
pub use perry_abi::{
    UI_STATE_ID_BAND_END, UI_STATE_ID_BAND_START, UI_WINDOW_ID_BAND_END, UI_WINDOW_ID_BAND_START,
};

/// Web Streams id band `[STREAM_ID_BAND_START, STREAM_ID_BAND_END)`, owned by
/// perry-stdlib `streams.rs`: the top sub-band of the pointer-tagged handle
/// band. A stream is a `POINTER_TAG` payload in this band, never a number.
pub const STREAM_ID_BAND_START: usize = 0x100000;
pub const STREAM_ID_BAND_END: usize = 0x200000;

/// True when `addr` lies in the small-handle band (including 0/null). A
/// payload in this band must never be dereferenced; route it to the handle
/// dispatch tables instead.
#[inline(always)]
pub fn is_handle_band(addr: usize) -> bool {
    addr < HANDLE_BAND_MAX
}

/// True for a plausible *live* handle id: non-zero and inside the handle
/// band. Mirrors the widespread `addr > 0 && addr < HANDLE_BAND_MAX` shape (0 is
/// null / INVALID_HANDLE, not a handle).
#[inline(always)]
pub fn is_small_handle(addr: usize) -> bool {
    (1..HANDLE_BAND_MAX).contains(&addr)
}

#[inline(always)]
pub fn is_common_handle_band(addr: usize) -> bool {
    (1..COMMON_HANDLE_BAND_END).contains(&addr)
}

#[inline(always)]
pub fn is_fetch_handle_band(addr: usize) -> bool {
    (FETCH_HANDLE_BAND_START..FETCH_HANDLE_BAND_END).contains(&addr)
}

/// Complement of [`is_handle_band`]: the payload is above the handle band and
/// may be treated as a candidate heap address (subject to
/// [`is_valid_obj_ptr`] / registry checks as the call site requires). Note
/// `0`/null is NOT above the band.
#[inline(always)]
pub fn is_above_handle_band(addr: usize) -> bool {
    addr >= HANDLE_BAND_MAX
}

/// True when `addr` is a Proxy cell. A Proxy is an ordinary nonmoving GC
/// allocation of kind `GC_TYPE_PROXY`, boxed under `POINTER_TAG` like every
/// other object, so the header byte decides (honest pointers: a
/// `POINTER_TAG` payload or a raw receiver derived from one names a
/// GC-headed object). Id-band and misaligned words are never Proxy cells and
/// are rejected before the header load.
#[inline(always)]
pub fn is_proxy_cell(addr: usize) -> bool {
    is_above_handle_band(addr)
        && addr.is_multiple_of(std::mem::align_of::<GcHeader>())
        && addr as u64 <= crate::value::POINTER_MASK
        // SAFETY: the honest-pointer invariant above.
        && crate::proxy_hooks::is_proxy_header(unsafe { &*((addr - GC_HEADER_SIZE) as *const GcHeader) })
}

/// True for the id of a `perry/ui` window or state.
pub fn is_ui_object_band(id: usize) -> bool {
    (UI_WINDOW_ID_BAND_START..UI_STATE_ID_BAND_END).contains(&id)
}

/// True when `id` is in the Web Streams sub-band of the handle band. Only a
/// `POINTER_TAG` payload can be a stream id; callers classify the tag first
/// (see `object::stream_handle_id`). No GC allocation lives in this band (it
/// is inside [`is_handle_band`]), so it is never dereferenced either.
#[inline(always)]
pub fn is_stream_id_band(id: usize) -> bool {
    (STREAM_ID_BAND_START..STREAM_ID_BAND_END).contains(&id)
}
const _: () = assert!(UI_STATE_ID_BAND_END == STREAM_ID_BAND_START);
const _: () = assert!(HANDLE_BAND_MAX == STREAM_ID_BAND_END);

/// The first address no allocation of this target can have: 48 address bits on
/// Linux and Android AArch64, 47 elsewhere.
pub(crate) const HEAP_ADDR_END: u64 = if cfg!(all(
    target_arch = "aarch64",
    any(target_os = "android", target_os = "linux")
)) {
    0x1_0000_0000_0000
} else {
    0x8000_0000_0000
};

/// Check if a pointer is a valid heap object (safe to dereference GcHeader).
/// Values below `HANDLE_BAND_MAX` (2 MiB) are likely INTERNAL_WORD_TAG extracts, small handles,
/// or null. The upper bound filters out NaN-box tag bits that leaked through.
/// Linux-family AArch64 targets can map userspace arenas anywhere in the full
/// low 48-bit VA range, including addresses with bit 47 set (observed under
/// the native Linux ARM provider gate around `0x0000_e000_...`). Those
/// addresses are still exactly representable in Perry's 48-bit NaN-box
/// payload. The half-range bound used by x86-64 canonical low addresses must
/// not reject them.
///
/// Issue #73 follow-up: raised the lower bound from 1 MB to 2 TB to reject
/// corrupted NaN-boxes whose 48-bit handle lands in the 1-2 TB window
/// (e.g. `0x00FF_0000_0000` from an `ArrayHeader { length: 0, capacity:
/// 255 }` read as u64). macOS mimalloc + arena allocations can also land
/// below 2 TB (observed around 45 GB in the Rust test harness). Linux glibc
/// and Windows mimalloc likewise allocate well below 2 TB (often in the
/// GB-to-tens-of-GB range); a 2 TB floor silently rejects legitimate object
/// pointers there — issues
/// #385/#386/#387 traced back to this exact filter on Windows.
///
/// #1136 / #1129: iOS-family *device* targets (aarch64-apple-ios,
/// -tvos, -watchos, -visionos) ship without mimalloc and use
/// libsystem_malloc, whose user allocations land in the same low range
/// as Android/Linux/Windows. Treat them like those platforms — the
/// downstream `GcHeader.obj_type` check is the real liveness guard.
/// The simulator (e.g. ios + target_abi = "sim") runs on the macOS host's
/// allocator too. Lowering the floor is safe because the handle-band check
/// and downstream obj_type validation do the real work.
///
/// NOTE: the platform `HEAP_MIN` floor on Linux/Android/macOS/iOS/Windows
/// (`0x1000`) is BELOW the handle band, so this predicate alone does NOT
/// reject small handles there — pair it with [`is_handle_band`] (or use
/// [`try_read_gc_header`], which does both) when the input can carry a
/// handle id. `scripts/check/addr_class_inventory.py` ratchets this: the
/// `lone-valid-obj-ptr` rule fails the build on any NEW unpaired call site.
///
/// #6279 — DO NOT "fix" this by raising `HEAP_MIN` to [`HANDLE_BAND_MAX`].
/// It looks like a one-character typo (the doc above says 1 MB, the constant
/// says 4 KB) and it is tempting, but the permissive floor is load-bearing:
/// several callers pass a handle-band id through here on purpose and rely on
/// it answering `true` so they can route the value onward. Raising the floor
/// was tried and measurably regressed `Object.defineProperty` on native
/// handles (started throwing TypeError) and the Proxy `apply` trap (lost its
/// arguments) — caught by `node-suite/zlib/handle-band-object-ops` and
/// `language/object/proxy-reflect` on Linux. Those dependents must be migrated to an
/// explicit band check FIRST; only then can this floor be raised.
#[inline(always)]
pub fn is_valid_obj_ptr(ptr: *const u8) -> bool {
    let addr = ptr as u64;
    #[cfg(any(
        target_os = "android",
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        // WASI (#11378): the whole wasm32 heap lives below 4 GiB, so the
        // 2 TiB floor below would reject every object. The link reserves a
        // stack-first region that keeps the heap above the handle band.
        target_os = "wasi",
    ))]
    const HEAP_MIN: u64 = 0x1000;
    #[cfg(not(any(
        target_os = "android",
        target_os = "macos",
        target_os = "linux",
        target_os = "windows",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "wasi",
    )))]
    const HEAP_MIN: u64 = 0x200_0000_0000;
    (HEAP_MIN..HEAP_ADDR_END).contains(&addr)
}

/// True when `addr` is outside every id band ([`is_handle_band`]: the handle band
/// AND the Web Streams band) and inside the platform heap range — i.e.
/// plausible to dereference as a GC allocation.
#[inline(always)]
pub(crate) fn is_plausible_heap_addr(addr: usize) -> bool {
    !is_handle_band(addr) && is_valid_obj_ptr(addr as *const u8)
}

/// Validated GcHeader read: magnitude-classify FIRST (reject the handle band
/// and implausible heap addresses), only then dereference
/// `addr - GC_HEADER_SIZE`. Returns `None` without touching memory for
/// handles, null, tag remnants, and out-of-range garbage.
///
/// # Safety
/// `addr` must either be a live GC allocation's user address or arbitrary
/// non-pointer bits; a STALE heap address that passes the magnitude checks is
/// still dereferenced (same contract as every existing call site — the
/// registries/`obj_type` checks layered above this are what catch reuse).
#[inline(always)]
pub(crate) unsafe fn try_read_gc_header(addr: usize) -> Option<&'static GcHeader> {
    if !is_plausible_heap_addr(addr) {
        return None;
    }
    try_read_gc_header_known_plausible(addr)
}

/// [`try_read_gc_header`] for a caller that already ran
/// [`is_plausible_heap_addr`] on this exact `addr` earlier in the same
/// straight-line scope, with no intervening collection or reassignment of
/// `addr`. Skips re-deriving that magnitude check.
///
/// `native_get::try_data_get_bytes`'s prototype-chain loop already branches
/// on `is_plausible_heap_addr(addr)` (paired with the arena-generation
/// classification) one statement above every call site this exists for, so
/// the plain [`try_read_gc_header`] was re-running the same handle-band /
/// heap-range compare a second time per step for free. `classify_heap_generation`
/// runs in between and writes its own cache, which is enough to stop LLVM's
/// CSE from eliding the duplicate call on its own (its side effect isn't
/// provably unrelated to `is_plausible_heap_addr`'s inputs from the
/// optimizer's point of view), so the redundancy was real, not just apparent.
///
/// # Safety
/// As [`try_read_gc_header`], plus: `is_plausible_heap_addr(addr)` must be
/// `true` for this `addr` already (unchecked here). Alignment is NOT part of
/// that precondition and is checked here — see the guard below for why it
/// cannot be hoisted into the caller's `is_plausible_heap_addr` proof.
#[inline(always)]
pub(crate) unsafe fn try_read_gc_header_known_plausible(addr: usize) -> Option<&'static GcHeader> {
    // Small-buffer slab allocations are heap-plausible but carry NO GcHeader —
    // `addr - GC_HEADER_SIZE` is the previous slab entry's data bytes, so a
    // brand probe (Temporal/Date/Map/Set `obj_type` check) would read a
    // content-dependent fake header and misroute (observed: `String(buffer)`
    // on a zlib result took the Temporal path and deref'd buffer bytes).
    if crate::buffer::is_small_buf_slab_addr(addr) {
        return None;
    }
    // A GC allocation's user address is always `align_of::<GcHeader>()`-aligned
    // (GC_HEADER_SIZE is a multiple of it), so a misaligned address can never
    // name one. Without this the magnitude checks admit IN-RANGE garbage such
    // as 0xABCDEF and the deref below is UB — in a debug build, a non-unwinding
    // "misaligned pointer dereference" abort that takes the whole test binary
    // down. `try_read_tracked_gc_header` has always checked this.
    //
    // Keep the guard in this delegate: its documented precondition only
    // proves `is_plausible_heap_addr`, which says nothing about alignment.
    // Direct callers remain safe, as do callers of `try_read_gc_header`.
    if !addr.is_multiple_of(std::mem::align_of::<GcHeader>()) {
        return None;
    }
    Some(&*((addr - GC_HEADER_SIZE) as *const GcHeader))
}

/// The GC header of a `POINTER_TAG` value, read without a provenance proof.
///
/// Honest-pointer invariant: every pointer constructor boxes an id-band
/// payload under `HANDLE_TAG` (or null), so a `POINTER_TAG` word names a
/// GC-headed object on this heap or in process-wide immortal space (image
/// strings, leaked symbol cells). `PERRY_GC_VERIFY_MARK` checks every such
/// word a collection scans. Raw untagged words keep [`try_read_tracked_gc_header`].
///
/// The tag test is the emitted receivers' fused compare (one subtract, one
/// unsigned compare), so it also refuses a null `POINTER_TAG` word at no cost.
#[inline(always)]
pub(crate) fn pointer_value_header(bits: u64) -> Option<&'static GcHeader> {
    const BIAS: u64 = crate::value::POINTER_TAG | HANDLE_BAND_MAX as u64;
    const SPAN: u64 = (1u64 << 48) - HANDLE_BAND_MAX as u64;
    if bits.wrapping_sub(BIAS) >= SPAN {
        return None;
    }
    // SAFETY: the invariant above; the header precedes every GC allocation.
    Some(unsafe { honest_header((bits & crate::value::POINTER_MASK) as usize) })
}

/// The address a receiver word names: the payload of a `POINTER_TAG` value, or
/// a raw untagged address. Every other tag, and every other Number, is a value
/// that names no object: `0`. Says nothing about what lives at the address.
#[inline(always)]
pub(crate) fn receiver_addr(bits: u64) -> usize {
    match bits & crate::value::TAG_MASK {
        0 => bits as usize,
        crate::value::POINTER_TAG => (bits & crate::value::POINTER_MASK) as usize,
        _ => 0,
    }
}

/// The GC header of an address that names a GC-headed object by
/// construction: an honest `POINTER_TAG` payload, or a word a runtime
/// structure or compiled code allocated itself (a shape's keys array, a
/// compiled box cell). No admission: the construction is the proof.
///
/// # Safety
/// `addr` must be the user address of a live GC allocation.
#[inline(always)]
pub(crate) unsafe fn honest_header(addr: usize) -> &'static GcHeader {
    &*((addr - GC_HEADER_SIZE) as *const GcHeader)
}

/// [`try_read_tracked_gc_header`] for a receiver word that may be a JS value:
/// a `POINTER_TAG` word answers from its header (honest pointers, no
/// admission); a raw untagged word keeps the allocator proof; every other
/// tag has no GC header here.
#[inline(always)]
pub(crate) fn tracked_header_of_bits(bits: u64) -> Option<std::ptr::NonNull<GcHeader>> {
    if let Some(header) = pointer_value_header(bits) {
        return Some(std::ptr::NonNull::from(header));
    }
    if bits >> 48 != 0 {
        return None;
    }
    // SAFETY: the tracked reader admits the raw word before any load.
    unsafe { try_read_tracked_gc_header(bits as usize) }
}

/// The receiver of a primitive dispatch, for a value entry whose answer does
/// not depend on WHICH Number the receiver is (a primitive `[[Set]]` target,
/// a symbol-keyed read on a Number: both start at `Number.prototype`, and
/// the `this` of an accessor travels separately).
///
/// A value whose top 16 bits are clear is a Number (a denormal, or +0); in
/// value context an object carries `POINTER_TAG`. The legacy decodes below
/// such an entry still read that shape as a raw object pointer, so the entry
/// hands them the Number 1.0 instead, which every one of them classifies as
/// a Number.
#[inline(always)]
pub(crate) fn number_receiver_for_dispatch(value: f64) -> f64 {
    if value.to_bits() >> 48 == 0 {
        1.0
    } else {
        value
    }
}

/// Candidate object address carried by a NaN-boxed JS value, decided by the
/// value's TAG before any magnitude test (#10479).
///
/// Only one representation names an address: a `POINTER_TAG` payload. Every
/// other tag is a primitive whose low 48 bits are not an address, and several
/// of them land inside the heap window, so the old "tag band `>= 0x7FF8` ⇒
/// payload" decode turned them into plausible-looking pointers:
///
/// * an inline SSO string packs its bytes plus a length byte — `"uri"` decodes
///   to `0x0300_0069_7275`, and `meta_capable_object` read a GC header below it
///   and segfaulted (ajv's `arg instanceof _Code`);
/// * an INT32 value / class ref carries its id — `Object.create`'s first
///   synthetic class id decodes to `0x8000_0000` (#10478's `C instanceof C`);
/// * heap strings, bigints, JS handles and the undefined/null/boolean markers.
///
/// All of those answer 0. So does every number, a bare top-16-clear word
/// included: in value context an object carries `POINTER_TAG`, so that word
/// is a denormal double (`1e-310` decodes into the heap window) or +0, never
/// a reference. No allocator lookup decides it: a Number whose bits equal a
/// live object's address is still a Number.
///
/// A non-zero `POINTER_TAG` answer is a CANDIDATE, not a validity proof — it
/// can still be a handle-band id — so pair it with a registry lookup or
/// [`try_read_gc_header`] before touching memory.
#[inline(always)]
pub fn object_ref_addr(value: f64) -> usize {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG {
        (bits & crate::value::POINTER_MASK) as usize
    } else {
        0
    }
}

/// The address or id an ABI word holds, which is either a raw pointer or a
/// boxed value. 0 for a Number and for an inline string, which name no cell. For
/// an argument that is a JS value and never a raw pointer, use
/// [`object_ref_addr`].
#[inline(always)]
pub(crate) const fn word_payload_addr(bits: u64) -> usize {
    const FIRST: u64 = crate::value::BIGINT_TAG >> 48;
    const LAST: u64 = crate::value::STRING_TAG >> 48;
    const HANDLE: u64 = crate::value::HANDLE_TAG >> 48;
    match bits >> 48 {
        0 | FIRST..=LAST | HANDLE => (bits & crate::value::POINTER_MASK) as usize,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TrackedGcStorage {
    Arena,
    Malloc,
}

/// Classify a candidate user address without dereferencing it.
///
/// The injected lookups keep the safety policy independently testable: a
/// low-address arena range must win on allocator membership, while every
/// handle-band value must be rejected before either lookup runs.
#[inline(always)]
fn classify_tracked_gc_header_with(
    addr: usize,
    arena_range_base: impl FnOnce(usize) -> Option<usize>,
    malloc_header_is_tracked: impl FnOnce(*const GcHeader) -> bool,
) -> Option<(usize, TrackedGcStorage)> {
    if is_handle_band(addr) {
        return None;
    }
    let header_addr = addr.checked_sub(GC_HEADER_SIZE)?;
    if let Some(range_base) = arena_range_base(addr) {
        // The payload and its header must belong to the same registered
        // range. This prevents a candidate at the first bytes of a mapped
        // range from back-reading the preceding page (#7742).
        return (header_addr >= range_base).then_some((header_addr, TrackedGcStorage::Arena));
    }
    malloc_header_is_tracked(header_addr as *const GcHeader)
        .then_some((header_addr, TrackedGcStorage::Malloc))
}

/// Arena-only brands require an allocation-authored object start, not just
/// range membership. Dead nursery starts disappear with their backing bitmap.
/// No allocation or collection occurs; the pointer remains valid for this leaf.
#[inline(never)]
pub(crate) unsafe fn try_read_tracked_arena_header_of_type(
    addr: usize,
    kind: u8,
) -> Option<std::ptr::NonNull<GcHeader>> {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        // Owned scheduler tokens live in stable host cells, outside Perry's
        // arena maps. Exact allocation identity supplies the equivalent proof;
        // type checks and forwarding rejection stay mandatory.
        return crate::gc::host_header(addr).filter(|header| {
            let header = header.as_ref();
            header.obj_type == kind && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        });
    }
    if is_handle_band(addr) {
        return None;
    }
    let header_addr = addr.checked_sub(GC_HEADER_SIZE)?;
    let (_, base, bitmap) = crate::arena::classify_heap_space_in_range(addr)?;
    if header_addr < base || header_addr % std::mem::align_of::<GcHeader>() != 0 {
        return None;
    }
    let header = std::ptr::NonNull::new(header_addr as *mut GcHeader)?;
    let h = header.as_ref();
    // The range proof makes these bytes readable. Another kind is the common
    // answer (a property read asks for a Map and a Set), and only a match needs
    // the proof that a cell starts here.
    (h.obj_type == kind
        && h.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && crate::arena::arena_header_is_object_start(header_addr, base, bitmap))
    .then_some(header)
}

// Test-only count of tracked-resolver probes, so a fast path can pin that
// it answered without one.
//
// Per thread: it is read as a before/after delta, so a process-wide counter
// would also count every concurrently running test's probes.
#[cfg(test)]
thread_local! {
    static TRACKED_HEADER_PROBES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn tracked_header_probe_count_for_tests() -> u64 {
    TRACKED_HEADER_PROBES.with(std::cell::Cell::get)
}

/// Locate a `GcHeader` only after allocator-owned metadata proves that `addr`
/// is a Perry GC allocation or an immutable executable image string. Unlike [`try_read_gc_header`], this does not use
/// an address-magnitude window as evidence of ownership: arena page membership
/// or an exact malloc-registry hit is required before the first header byte is
/// touched. The header's type, size, and arena flag are then validated.
///
/// This is the canonical gate for code that must distinguish live Perry GC
/// allocations from registry handles, synthetic pointers, and unrelated
/// allocations before dereferencing a header.
///
/// # Safety
/// The returned pointer is valid only while the allocation remains live and on
/// the current runtime thread. Callers must not dereference it after an
/// allocation or collection safepoint. Returning a raw pointer is deliberate:
/// some checked callers install forwarding metadata, so this gate must not
/// manufacture a shared reference and then write through a cast of it.
/// Image headers are read-only: a caller must honor their pinned/marked image
/// representation and never mutate them or treat them as an arena allocation.
///
/// Out of line, with the allocator lookup folded into its one body: the
/// probe sits on generic receiver paths (`has_cell_type`, own-key and
/// expando checks, raw-word admission), and inlining its admission tail into
/// each of them pushes those callers past LLVM's inlining budget.
#[inline(never)]
pub(crate) unsafe fn try_read_tracked_gc_header(
    addr: usize,
) -> Option<std::ptr::NonNull<GcHeader>> {
    tracked_gc_header_admitting(addr, crate::gc::gc_type_is_known)
}

/// The tracked-header probe's answer for a collector-time caller that must
/// not read a refused address as an absent one.
pub(crate) enum TrackedProbe {
    /// A tracked cell (or an image cell) of a known type.
    Live(std::ptr::NonNull<GcHeader>),
    /// Proven: no tracked cell of a known type is at the address.
    Dead,
    /// The host's final-liveness query is installed and does not attribute
    /// the address: no header read is authorized and nothing is proven.
    /// A prune keeps what it names.
    #[cfg_attr(not(feature = "external-gc"), allow(dead_code))]
    Unknown,
}

#[cfg(all(test, feature = "external-gc"))]
thread_local! {
    /// Sabotage switch: answer Unknown as Dead (the pre-HOSTPROBE1 reading).
    pub(crate) static UNKNOWN_READS_DEAD_SABOTAGE: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(all(test, feature = "external-gc"))]
thread_local! {
    /// Test hosts that decline a mortal, host-owned list on purpose set this;
    /// the assertion below is otherwise live in every debug test.
    pub(crate) static UNKNOWN_MORTAL_ALLOWED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// HOSTPROBE1: a prune that keeps an entry on [`TrackedProbe::Unknown`] relies
/// on the host declining only immortal addresses: an image cell (realm or
/// program section) or a permanent symbol cell (the leaked symbol space). A
/// host that declined a mortal address would leave a trie node or memo naming
/// freed memory. Range tests only, no load; compiled out of release builds.
#[inline]
pub(crate) fn debug_assert_unknown_is_immortal(addr: usize) {
    #[cfg(debug_assertions)]
    {
        #[cfg(all(test, feature = "external-gc"))]
        if UNKNOWN_MORTAL_ALLOWED.with(std::cell::Cell::get) {
            return;
        }
        debug_assert!(
            crate::gc::image_cells::is_image_cell(addr)
                || crate::symbol::is_permanent_symbol_space(addr),
            "host declined a mortal address (neither an image cell nor a permanent symbol): {addr:#x}"
        );
    }
    #[cfg(not(debug_assertions))]
    let _ = addr;
}

/// [`try_read_tracked_gc_header`] with the refusal kept apart from absence.
/// Only the host post-trace installs a liveness query, so only a collector-time
/// caller (a dead-owner prune) can see [`TrackedProbe::Unknown`]; mutator code
/// keeps the two-way probe.
///
/// # Safety
/// As [`try_read_tracked_gc_header`].
#[cold]
pub(crate) unsafe fn probe_tracked_gc_header(addr: usize) -> TrackedProbe {
    #[cfg(feature = "external-gc")]
    if matches!(
        crate::gc::host_classify(addr),
        Some(crate::gc::HostClass::Unattributed)
    ) {
        #[cfg(test)]
        if UNKNOWN_READS_DEAD_SABOTAGE.with(std::cell::Cell::get) {
            return TrackedProbe::Dead;
        }
        return TrackedProbe::Unknown;
    }
    match try_read_tracked_gc_header(addr) {
        Some(header) => TrackedProbe::Live(header),
        None => TrackedProbe::Dead,
    }
}

/// [`try_read_tracked_gc_header`] for a caller that only accepts one type id:
/// the type admission is `obj_type == kind` instead of the generic known-type
/// test, with the same allocator proof and size/arena checks. `kind` must be a
/// known type id. Out of line for the same reason.
#[inline(never)]
pub(crate) unsafe fn try_read_tracked_gc_header_of_type(
    addr: usize,
    kind: u8,
) -> Option<std::ptr::NonNull<GcHeader>> {
    debug_assert!(crate::gc::gc_type_is_known(kind));
    tracked_gc_header_admitting(addr, |obj_type| obj_type == kind)
}

/// Distinguish an owned cell of another kind from an address outside the
/// tracked heap. Symbol's immortal fallback needs that distinction: ordinary
/// receivers must reject the brand before any immortal-registry lookup.
/// The allocator proof precedes every read; a negative kind needs no generic
/// known-kind, size or arena-flag validation. No allocation occurs. This leaf
/// folds into the one out-of-line Symbol admission helper, its sole caller.
#[inline(always)]
pub(crate) unsafe fn tracked_gc_type_matches(addr: usize, kind: u8) -> Option<bool> {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        // Symbol's fast screen has its own range path. Use the same exact
        // host attribution as the general tracked-header path; Unknown never
        // authorizes a prefix read or becomes a negative header proof.
        return crate::gc::host_header(addr).map(|header| (*header.as_ptr()).obj_type == kind);
    }
    if is_handle_band(addr) {
        return None;
    }
    let header_addr = addr.checked_sub(GC_HEADER_SIZE)?;
    // One page classification serves both the range proof and the start
    // bitmap: this is the Symbol brand on every pointer-tagged value probe.
    if let Some((_, range_base, bitmap)) = crate::arena::classify_heap_space_in_range(addr) {
        // The payload and its header must belong to the same registered
        // range (#7742).
        if header_addr < range_base {
            return None;
        }
        if header_addr % std::mem::align_of::<GcHeader>() != 0 {
            return Some(false);
        }
        let header = header_addr as *const GcHeader;
        if (*header).obj_type != kind {
            return Some(false);
        }
        // Matching payload bytes are not an allocation identity. Only
        // positives need the start bitmap.
        if !crate::arena::arena_header_is_object_start(header_addr, range_base, bitmap) {
            return Some(false);
        }
        return Some(
            (*header).size as usize >= GC_HEADER_SIZE
                && (*header).gc_flags & crate::gc::GC_FLAG_ARENA != 0
                && (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0,
        );
    }
    if !crate::gc::gc_malloc_header_is_tracked(header_addr as *const GcHeader) {
        return None;
    }
    if header_addr % std::mem::align_of::<GcHeader>() != 0 {
        return Some(false);
    }
    let header = header_addr as *const GcHeader;
    if (*header).obj_type != kind {
        return Some(false);
    }
    Some(
        (*header).size as usize >= GC_HEADER_SIZE
            && (*header).gc_flags & crate::gc::GC_FLAG_ARENA == 0
            && (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0,
    )
}

#[inline(always)]
unsafe fn tracked_gc_header_admitting(
    addr: usize,
    admit: impl Fn(u8) -> bool,
) -> Option<std::ptr::NonNull<GcHeader>> {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        let header = match crate::gc::host_header(addr) {
            Some(header) => header,
            // A final-liveness Unknown cannot authorize any header read.
            None if crate::gc::host_liveness(addr).is_some() => return None,
            // Outside collection, the immutable images remain a valid
            // attribution source: executable string literals, and the cells
            // of the realm image (a static seed's key list, an image object),
            // which no host heap owns.
            None => image::header(addr)
                .or_else(|| realm::header(addr))
                .or_else(|| program_image::header(addr))?,
        };
        return admit((*header.as_ptr()).obj_type).then_some(header);
    }
    #[cfg(test)]
    TRACKED_HEADER_PROBES.with(|probes| probes.set(probes.get() + 1));
    let Some((header_addr, storage)) = classify_tracked_gc_header_with(
        addr,
        crate::arena::classify_cell_base,
        crate::gc::gc_malloc_header_is_tracked,
    ) else {
        // Outside every allocator: an immutable image string, or a cell of the
        // realm image (WRT), or a CTEVAL program cell: all immortal and
        // admitted by their sections.
        let header = image::header(addr)
            .or_else(|| realm::header(addr))
            .or_else(|| program_image::header(addr))?;
        return admit((*header.as_ptr()).obj_type).then_some(header);
    };
    if header_addr % std::mem::align_of::<GcHeader>() != 0 {
        return None;
    }
    let header = std::ptr::NonNull::new(header_addr as *mut GcHeader)?;
    let header_ptr = header.as_ptr();
    if !admit((*header_ptr).obj_type) {
        return None;
    }
    if ((*header_ptr).size as usize) < GC_HEADER_SIZE {
        return None;
    }
    let header_is_arena = (*header_ptr).gc_flags & crate::gc::GC_FLAG_ARENA != 0;
    if header_is_arena != matches!(storage, TrackedGcStorage::Arena) {
        return None;
    }
    Some(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_or_inline_string_is_no_address() {
        let object = crate::object::js_object_alloc(0, 0) as usize;
        let boxed = crate::value::js_nanbox_pointer(object as i64);
        assert_eq!(object_ref_addr(boxed), object);
        assert_eq!(word_payload_addr(boxed.to_bits()), object);
        assert_eq!(word_payload_addr(object as u64), object);
        assert_eq!(word_payload_addr(crate::value::HANDLE_TAG | 7), 7);
        // The low 48 bits of each word below equal the object's address, and
        // the first is a positive denormal Number.
        assert_eq!(object_ref_addr(f64::from_bits(object as u64)), 0);
        let inline_string = crate::value::SHORT_STRING_TAG | object as u64;
        let number = 1.0f64.to_bits() | object as u64;
        let negative = (-1.0f64).to_bits() | object as u64;
        let tiny = 0x8000_0000_0000_0000 | object as u64;
        for word in [inline_string, number, negative, tiny] {
            assert_eq!(word_payload_addr(word), 0, "{word:#x}");
            assert_eq!(object_ref_addr(f64::from_bits(word)), 0, "{word:#x}");
        }
    }

    #[test]
    fn band_layout_is_contiguous_and_contained() {
        const {
            assert!(COMMON_HANDLE_BAND_END <= FETCH_HANDLE_BAND_START);
            assert!(FETCH_HANDLE_BAND_START < FETCH_HANDLE_BAND_END);
            assert!(FETCH_HANDLE_BAND_END <= UI_WINDOW_ID_BAND_START);
            assert!(UI_WINDOW_ID_BAND_START < UI_WINDOW_ID_BAND_END);
            assert!(UI_WINDOW_ID_BAND_END <= UI_STATE_ID_BAND_START);
            assert!(UI_STATE_ID_BAND_START < UI_STATE_ID_BAND_END);
            assert!(UI_STATE_ID_BAND_END <= STREAM_ID_BAND_START);
            assert!(STREAM_ID_BAND_END <= HANDLE_BAND_MAX);
        }
    }

    #[test]
    fn handle_band_predicates() {
        // The #4800 shape: a first-allocation fetch Headers handle.
        assert!(is_handle_band(0x40000));
        assert!(is_small_handle(0x40000));
        // Proxy ids (#2846), zlib (#1843), common registry, null.
        assert!(!is_proxy_cell(0xF0000));
        assert!(!is_proxy_cell(0xF_FFF8));
        assert!(!is_proxy_cell(0x40000));
        assert!(is_handle_band(0xE0000));
        assert!(is_handle_band(1));
        assert!(is_handle_band(0));
        assert!(!is_small_handle(0));
        // First heap-plausible address.
        assert!(!is_handle_band(HANDLE_BAND_MAX));
        assert!(is_above_handle_band(HANDLE_BAND_MAX));
        assert!(!is_small_handle(HANDLE_BAND_MAX));
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn try_read_gc_header_rejects_handles_without_deref() {
        // Would SIGSEGV on Linux if dereferenced (#4665/#4800) — must be None
        // purely from the magnitude check.
        for addr in [
            0usize, 1, 0x1008, 0x10000, 0x40000, 0x4000c, 0xF0000, 0xF_FFF8,
        ] {
            assert!(unsafe { try_read_gc_header(addr) }.is_none());
        }
        // Tag remnants / out-of-range bits.
        assert!(unsafe { try_read_gc_header(0x7FFD_0000_0000_0000) }.is_none());
    }

    #[cfg(target_pointer_width = "64")]
    /// #10479: only a `POINTER_TAG` payload or a raw pointer names an address.
    /// Every primitive band answers 0 — in particular the SSO and INT32 bands,
    /// whose payloads decode into the heap window.
    #[test]
    fn object_ref_addr_classifies_by_tag_before_magnitude() {
        use crate::value::{
            BIGINT_TAG, INTERNAL_WORD_TAG, JS_HANDLE_TAG, POINTER_TAG, SHORT_STRING_TAG,
            STRING_TAG, TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED,
        };
        let heap_addr = 0x7F12_3456_7890usize;
        let primitives = [
            SHORT_STRING_TAG | 0x0300_0069_7275, // "uri"
            SHORT_STRING_TAG | 0x0100_0000_0061, // "a"
            SHORT_STRING_TAG,                    // ""
            INTERNAL_WORD_TAG | 0x8000_0000,     // synthetic class ref
            INTERNAL_WORD_TAG | 5,
            STRING_TAG | heap_addr as u64,
            BIGINT_TAG | heap_addr as u64,
            JS_HANDLE_TAG | 7,
            TAG_UNDEFINED,
            TAG_NULL,
            TAG_TRUE,
            TAG_FALSE,
            1.5f64.to_bits(),
            f64::NAN.to_bits(),
            (-0.0f64).to_bits(),
            0,
            // Denormal doubles: top 16 bits clear, low bits in the heap
            // window, but no allocator owns them.
            1e-310f64.to_bits(),
        ];
        for bits in primitives {
            assert_eq!(
                object_ref_addr(f64::from_bits(bits)),
                0,
                "{bits:#018x} is a primitive, not an address"
            );
        }
        assert_eq!(
            object_ref_addr(f64::from_bits(POINTER_TAG | heap_addr as u64)),
            heap_addr
        );
        // A POINTER_TAG handle id is still a candidate; callers band-check it.
        assert_eq!(
            object_ref_addr(f64::from_bits(POINTER_TAG | 0x40001)),
            0x40001
        );
        // A Number whose bits equal an allocator-owned object's address is
        // still a Number: no ownership lookup turns it into a reference.
        let obj = crate::object::js_object_alloc(0, 0) as usize;
        assert_eq!(object_ref_addr(f64::from_bits(obj as u64)), 0);
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn tracked_gc_classifier_accepts_injected_low_arena_membership() {
        use std::cell::Cell;

        // 4 GiB is well below the legacy 2 TiB macOS floor. Membership in a
        // registered arena range, not this magnitude, is the ownership proof.
        // The array install-path test injects this candidate because mapping a
        // fixed low address in the test process would be platform-dependent.
        const LOW_USER: usize = 0x1_0000_0008;
        const LOW_RANGE_BASE: usize = LOW_USER - GC_HEADER_SIZE;
        const { assert!(LOW_USER < 0x200_0000_0000) };
        let malloc_lookup_ran = Cell::new(false);
        assert_eq!(
            classify_tracked_gc_header_with(
                LOW_USER,
                |_| Some(LOW_RANGE_BASE),
                |_| {
                    malloc_lookup_ran.set(true);
                    false
                },
            ),
            Some((LOW_RANGE_BASE, TrackedGcStorage::Arena))
        );
        assert!(!malloc_lookup_ran.get());
    }

    #[test]
    fn tracked_gc_classifier_rejects_handle_boundaries_before_lookup() {
        for addr in [0, 1, COMMON_HANDLE_BAND_END, HANDLE_BAND_MAX - 1] {
            assert_eq!(
                classify_tracked_gc_header_with(
                    addr,
                    |_| panic!("handle must not reach the arena classifier"),
                    |_| panic!("handle must not reach the malloc registry"),
                ),
                None
            );
        }

        // The first address outside the handle band is still rejected when
        // neither allocator owns it, without a header dereference.
        assert_eq!(
            classify_tracked_gc_header_with(HANDLE_BAND_MAX, |_| None, |_| false),
            None
        );
    }

    #[test]
    fn try_read_tracked_gc_header_rejects_unrelated_allocation() {
        #[repr(C)]
        struct SyntheticAllocation {
            header: GcHeader,
            payload: u64,
        }

        let make_synthetic = || SyntheticAllocation {
            header: GcHeader {
                obj_type: crate::gc::GC_TYPE_ARRAY,
                gc_flags: 0,
                _reserved: 0,
                size: std::mem::size_of::<SyntheticAllocation>() as u32,
            },
            payload: 0,
        };
        let stack_synthetic = make_synthetic();
        let stack_user = &stack_synthetic.payload as *const u64 as usize;
        assert!(unsafe { try_read_tracked_gc_header(stack_user) }.is_none());

        let heap_synthetic = Box::new(make_synthetic());
        let heap_user = &heap_synthetic.payload as *const u64 as usize;
        assert!(unsafe { try_read_tracked_gc_header(heap_user) }.is_none());
    }

    /// Every id of every band, at both edges and in the middle.
    fn id_band_samples() -> Vec<usize> {
        let mut ids = vec![0, 1, 8, 0x1000, 0x1008];
        for (start, end) in [
            (1, COMMON_HANDLE_BAND_END),
            (FETCH_HANDLE_BAND_START, FETCH_HANDLE_BAND_END),
            (UI_STATE_ID_BAND_START, UI_STATE_ID_BAND_END),
            (STREAM_ID_BAND_START, STREAM_ID_BAND_END),
        ] {
            ids.extend([start, start + 8, ((start + end) / 2) & !7, end - 8, end - 1]);
        }
        ids
    }

    #[test]
    fn pointer_gates_reject_every_id_band() {
        for id in id_band_samples() {
            assert!(is_handle_band(id), "{id:#x} must classify as an id");
            assert!(!is_plausible_heap_addr(id), "{id:#x} passed the heap gate");
            assert!(
                unsafe { try_read_gc_header(id) }.is_none(),
                "{id:#x} reached a header read"
            );
            assert_eq!(
                classify_tracked_gc_header_with(
                    id,
                    |_| panic!("id {id:#x} reached the arena classifier"),
                    |_| panic!("id {id:#x} reached the malloc registry"),
                ),
                None
            );
            assert!(unsafe { try_read_tracked_gc_header(id) }.is_none());
        }
        // The first address past the stream band is a candidate again.
        assert!(!is_handle_band(STREAM_ID_BAND_END));
        assert!(is_plausible_heap_addr(STREAM_ID_BAND_END));
    }

    #[test]
    fn stream_id_band_is_the_top_of_the_handle_band() {
        assert!(is_stream_id_band(STREAM_ID_BAND_START));
        assert!(is_stream_id_band(HANDLE_BAND_MAX - 1));
        assert!(!is_stream_id_band(UI_STATE_ID_BAND_END - 1));
        assert!(is_handle_band(STREAM_ID_BAND_START));
        assert!(is_small_handle(STREAM_ID_BAND_START));
        assert!(!is_proxy_cell(STREAM_ID_BAND_START));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_accepts_heap_addresses_below_two_tb() {
        // The Rust test harness has observed mimalloc allocations around
        // 45 GB. Classification is purely numeric and must not dereference
        // this representative address. In #8905 this gate was reached by the
        // RegExp header-brand fallback across prebuilt-stdlib runtime copies;
        // rejecting the address made dependency-side `.test()` dispatch miss.
        let low_macos_heap_addr = 0x0000_000a_0000_0000usize;
        assert!(is_valid_obj_ptr(low_macos_heap_addr as *const u8));
        assert!(is_plausible_heap_addr(low_macos_heap_addr));
    }

    #[cfg(all(
        target_arch = "aarch64",
        any(target_os = "android", target_os = "linux")
    ))]
    #[test]
    fn linux_family_aarch64_accepts_the_full_low_48_bit_heap_range() {
        // The provider-dylib regression allocated its first ObjectHeader in
        // this half of the AArch64 userspace range. It remains a plain 48-bit
        // NaN-box payload; only x86-64's canonical-address rule excludes it.
        assert!(is_valid_obj_ptr(0x0000_e000_0000_1000usize as *const u8));
        assert!(is_plausible_heap_addr(0x0000_e000_0000_1000));
        assert!(!is_valid_obj_ptr(0x0001_0000_0000_0000usize as *const u8));
    }
}

#[cfg(test)]
mod known_plausible_alignment_tests {
    use super::*;

    #[cfg(target_pointer_width = "64")]
    /// The alignment guard must be reachable from the DIRECT call path, not
    /// only through [`try_read_gc_header`].
    ///
    /// `try_read_gc_header` checks plausibility then delegates. The delegate's
    /// documented precondition is only `is_plausible_heap_addr`, which is
    /// `is_above_handle_band && is_valid_obj_ptr`, which says nothing about
    /// alignment, so satisfying it does not transfer the guarantee.
    ///
    /// This asserts the property at the delegate. Remove the guard and a debug
    /// build aborts here with "misaligned pointer dereference" rather than
    /// failing — which is itself the point: the failure mode is a
    /// non-unwinding abort that takes the whole test binary down, so it must
    /// be caught by a guard rather than observed as a test failure.
    #[test]
    fn the_delegate_rejects_a_misaligned_in_range_address() {
        let align = std::mem::align_of::<GcHeader>();
        assert!(align > 1, "test is vacuous if GcHeader is byte-aligned");

        // Deliberately in-range-looking but misaligned: exactly the shape the
        // magnitude checks admit and the deref cannot survive.
        for skew in 1..align {
            let addr = 0x0000_0001_0000_0000usize + skew;
            assert!(
                !addr.is_multiple_of(align),
                "fixture must be misaligned, or the assertion below is vacuous"
            );
            // SAFETY: the guard under test must return `None` before any deref.
            let got = unsafe { try_read_gc_header_known_plausible(addr) };
            assert!(
                got.is_none(),
                "misaligned addr {addr:#x} must be refused by the delegate, \
                 not dereferenced"
            );
        }
    }

    #[cfg(target_pointer_width = "64")]
    /// The same property through the wrapper, so both entry points are pinned.
    #[test]
    fn the_wrapper_also_rejects_a_misaligned_in_range_address() {
        let align = std::mem::align_of::<GcHeader>();
        let addr = 0x0000_0001_0000_0000usize + 1;
        assert!(!addr.is_multiple_of(align));
        // SAFETY: as above.
        assert!(unsafe { try_read_gc_header(addr) }.is_none());
    }
}

#[cfg(any(test, all(feature = "wasm-image-selftest", target_family = "wasm")))]
#[path = "addr_class/image_checks.rs"]
mod image_checks;
#[cfg(test)]
#[path = "addr_class/image_tests.rs"]
mod image_tests;

/// Run the image classifier checks inside the linked program (see
/// `image_checks.rs`); only an archive built for that purpose carries them.
#[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
pub(crate) fn wasm_image_selftest() {
    image_checks::run_all();
}

#[path = "addr_class/image.rs"]
mod image;

/// Is `addr` an image string (the compiled program's or the runtime's)? The
/// linker bounds are checked before any header is read, so a weak table entry
/// needs no dereference of a host payload.
#[cfg(any(feature = "external-gc", test, debug_assertions))]
pub(crate) fn is_static_string_address(addr: usize) -> bool {
    // SAFETY: `header` validates the address against the image bounds first.
    unsafe { image::header(addr).is_some() }
}

#[path = "addr_class/realm.rs"]
pub(crate) mod realm;

#[path = "addr_class/program_image.rs"]
pub(crate) mod program_image;

/// Validate the string layout after the canonical ownership/type admission.
/// The empty singleton has no GC header and is admitted by exact identity.
/// No allocation or collection may occur while the returned header is used.
#[inline(never)]
pub(crate) unsafe fn try_read_string_header<'a>(
    ptr: *const crate::string::StringHeader,
) -> Option<&'a crate::string::StringHeader> {
    if ptr == crate::string::js_get_empty_string() {
        return Some(&*ptr);
    }
    let gc = try_read_tracked_gc_header_of_type(ptr as usize, crate::gc::GC_TYPE_STRING)?;
    let size = gc.as_ref().size as usize;
    if size < GC_HEADER_SIZE + std::mem::size_of::<crate::string::StringHeader>() {
        return None;
    }
    // Arena membership proves the GC header readable, but a forged interior
    // address must not let the larger StringHeader or its bytes cross a block
    // boundary. Image admission already checks its complete section extent;
    // malloc admission is exact and its size is allocator-authored.
    let arena_base = if gc.as_ref().gc_flags & crate::gc::GC_FLAG_ARENA != 0 {
        let base = crate::arena::classify_cell_base(ptr as usize)?;
        let last =
            (ptr as usize).checked_add(std::mem::size_of::<crate::string::StringHeader>() - 1)?;
        if crate::arena::classify_cell_base(last) != Some(base) {
            return None;
        }
        Some(base)
    } else {
        None
    };
    let string = &*ptr;
    let storage = GC_HEADER_SIZE + std::mem::size_of::<crate::string::StringHeader>();
    if string.byte_len > string.capacity || string.capacity as usize > size - storage {
        return None;
    }
    if let Some(base) = arena_base {
        let last = (ptr as usize)
            .checked_add(std::mem::size_of::<crate::string::StringHeader>())?
            .checked_add(string.capacity as usize)?
            .checked_sub(1)?;
        if crate::arena::classify_cell_base(last) != Some(base) {
            return None;
        }
    }
    Some(string)
}

/// Is `addr` (a string payload address) inside the string image section,
/// where the static image strings live (not an allocated image-marked atom)?
#[cfg(test)]
pub(crate) fn in_string_image_section_for_tests(addr: usize) -> bool {
    let (start, end) = image::bounds();
    (start..end).contains(&addr)
}

#[cfg(test)]
pub(crate) fn image_string_for_tests() -> *const crate::string::StringHeader {
    image_tests::image_string()
}

/// Linear memory starts at address 0, so on wasm32 the link decides whether a
/// real address can fall in the small-handle band. The stack goes first and
/// static data after it (`link/wasi.rs` `STACK_SIZE`, `build.rs` for the
/// runtime's own test link): a property-key atom in the data segment below
/// `HANDLE_BAND_MAX` was read as a handle id, and `JSON.parse` or a
/// Writable's `write` read back undefined.
#[cfg(all(test, target_arch = "wasm32"))]
mod linear_memory_layout_tests {
    use super::HANDLE_BAND_MAX;

    unsafe extern "C" {
        /// wasm-ld: the end of the stack, where static data begins.
        static __stack_high: u8;
    }

    #[test]
    fn static_data_lies_above_the_handle_band() {
        let data_start = unsafe { std::ptr::addr_of!(__stack_high) } as usize;
        assert!(
            data_start >= HANDLE_BAND_MAX,
            "static data starts at {data_start:#x}, inside the handle band"
        );
        let atom = crate::string::intern_ascii_literal(b"write") as usize;
        assert!(
            atom >= HANDLE_BAND_MAX,
            "key atom {atom:#x} in the handle band"
        );
    }
}
