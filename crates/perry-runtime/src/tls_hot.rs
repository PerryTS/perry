//! One thread-local resolution for the whole allocation hot path (#7469).
//!
//! # Why this exists
//!
//! On Darwin every `thread_local!` access is an out-of-line call to
//! `_tlv_get_addr` in `libdyld`. Unlike ELF's `local-exec` / `initial-exec`
//! models it is a real call — not inlined, not cached across accesses, and it
//! clobbers caller-saved registers at the site. LLVM *can* CSE repeated
//! accesses to the **same** thread-local within a function, but two different
//! thread-locals are two different descriptors, so N distinct thread-locals on
//! one code path cost N calls no matter how well the path inlines.
//!
//! The runtime declares 237 `thread_local!` blocks, and a single
//! `{v, w}` object literal touches roughly a dozen of them: the arena and its
//! inline bump state, the free-list flag, the birth-flag cell, the layout side
//! tables, the page-generation cache the write barrier classifies against, and
//! the temp-root stack. Measured on `gc-handoff/bench/churn.ts` at
//! `351742d30`, `_tlv_get_addr` was **34.2% of all self time** — more than the
//! allocation work it was gating, and invisible to `PERRY_GC_TRACE` because it
//! is mutator time, not pause time.
//!
//! # What this does
//!
//! [`HotTls`] caches the **addresses** of those thread-locals in one
//! `const`-initialised thread-local. The storage does not move: every field is
//! the address of the existing `thread_local!` in its owning module, so
//! initialisation order, lazy init, and destructor registration are all
//! unchanged. A hot path pays one `_tlv_get_addr` call (for `HOT` itself, which LLVM
//! then CSEs across the whole inlined region)
//! plus N loads from one cache line.
//!
//! # Do not add a field — declare with [`crate::perry_thread_local`]
//!
//! The seventeen named fields below are a **closed set**. They are the
//! allocation path, they have fixed offsets, and they are kept because a fixed
//! offset is one load cheaper than a claimed slot on the hottest path in the
//! runtime. Nothing else belongs there.
//!
//! A named field takes four manual steps: a slot, a `…_hot_addr()` provider, a line in
//! [`fill`], and a line in `tests::cached_addresses_match_thread_locals`. The last is
//! load-bearing, because the slots are untyped (`*mut u8`) so a mis-wired `fill` would
//! hand out a correctly-typed reference to the *wrong* object.
//!
//! That contract cannot scale to ~520 declarations, and it gets the default backwards:
//! forgetting it produces a **working slow path**, not a build error (measured up to 20.5%
//! of `asyncpipe`, whose Map/Set registries, buffer brands and descriptor state were on
//! nobody's list).
//!
//! [`crate::perry_thread_local`] is the default: same syntax as
//! `thread_local!`, same `with`/`try_with` at every call site, and the address
//! lands in a generic slot of this same cache with **nothing to wire**. The
//! declaration generates its own storage, its own resolver and its own typed
//! key, so the cross-cast hazard above cannot be expressed — and it installs a
//! teardown guard exactly when the value has a destructor, which the named
//! fields do not have at all. `scripts/check/check_thread_locals.py` makes a new raw
//! `thread_local!` a build error unless it is recorded as deliberately cold,
//! and `scripts/test/tls_budget_gate.sh` measures the outcome on two programs whose
//! paths are deliberately *not* among these seventeen.
//!
//! # Lifetime
//!
//! The accessors hand out `&'static` references. That is sound for the *cache*
//! (const-init, no `Drop`, so it is never destroyed) and carries exactly the
//! same thread-teardown exposure the runtime already has for `ARENA` and
//! `INLINE_STATE`, whose raw pointers are handed to generated code by
//! `js_inline_arena_state`. It is not an invitation to send one across
//! threads, and the pointee types (`Cell`, `RefCell`, `UnsafeCell`) are all
//! `!Sync`, so the compiler refuses that on its own.
//!
//! # Reaching the cache without a TLS resolution (#7469 structural half)
//!
//! Caching the addresses leaves one resolution: `HOT` is itself a `thread_local!`, so
//! every runtime function that reads any hot field pays one `_tlv_get_addr` call.
//! Symbolicated on the pinned quiet host at `9938cbc1a`, that residue was **27.0% of
//! `churn_alloc`**, and its call-graph attribution was not diffuse: **seven functions carried
//! 98% of it, and every one of the seven resolves `HOT`** — `write_barrier_decoded_parent`
//! (19.3%), `layout_forget_object` (18.9%), `js_object_alloc_class_inline_keys` (18.5%),
//! `arena_alloc` (14.9%), `js_write_barrier_slot` (9.2%), `barrier_child_prologue` (8.8%) and
//! `typed_shape_layout_entry` (8.4%). Two of them resolve *nothing else*.
//!
//! So the structural fix is to make reaching `HOT` free rather than to thread a
//! context pointer through 2994 `.with()` sites. On Apple aarch64 the pthread
//! thread-specific-data array is directly addressable from `TPIDRRO_EL0` —
//! that is how `pthread_getspecific` itself is implemented, and what mimalloc
//! (already linked into this runtime) does on this platform. Publishing the
//! cache's address into one `pthread_key_create` slot turns the resolution
//! from an out-of-line call that clobbers caller-saved registers into `mrs` +
//! two loads that LLVM can CSE across a whole function.
//!
//! [`darwin_tsd`] carries the self-check that makes this safe to ship: the
//! publishing thread reads the slot back through the direct path and compares
//! it against what `pthread_setspecific` was handed. A mismatch — the shape a
//! future OS change would take — disables the direct path process-wide and
//! every thread falls back to `_tlv_get_addr`, permanently and silently
//! correctly. It cannot degrade into reading a wrong address.

// Android uses pooled storage with the same try_with failure semantics. Other
// platforms keep std's storage and exact AccessError type.
#[cfg(target_os = "android")]
pub use crate::tls_os_pool::AccessError;
#[cfg(not(target_os = "android"))]
pub use std::thread::AccessError;

use std::cell::{Cell, UnsafeCell};

#[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
mod single_thread;
#[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
pub use single_thread::{HotRef, LazyStatic, LocalKey, StaticCell};
/// The key type `thread_local!` declares in this crate.
#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
pub use std::thread::LocalKey;

/// How many generic [`HotKey`] slots one thread's cache can hold.
///
/// One `*mut u8` each, in `__thread_bss`, so the cost is address space rather
/// than image size. `perry-runtime` declares ~520 `thread_local!`s in total, so
/// this leaves headroom for every one of them plus `perry-stdlib`'s.
///
/// Overflow is *correct* — a declaration that cannot get a slot simply falls
/// back to the plain `thread_local!` path forever — but it is **silent**, which
/// is precisely the failure mode this file exists to abolish. So two things
/// watch it: `scripts/check/check_thread_locals.py` fails the build when the
/// declaration count approaches this ceiling, and `claimed_slots` lets the
/// runtime budget gate reject a run that reached it.
pub const HOT_SLOT_CAPACITY: usize = 768;

/// A [`SlotId`] that has never been claimed.
const SLOT_UNASSIGNED: u32 = u32::MAX;
/// A [`SlotId`] that asked for a slot after the last one was handed out. Both
/// sentinels are `>= HOT_SLOT_CAPACITY`, so the one bound check on the hot path
/// rejects them together.
const SLOT_OVERFLOW: u32 = u32::MAX - 1;

/// Cached addresses of the per-thread state on the allocation hot path.
///
/// Slots are untyped so each owning module keeps its storage type private;
/// the typed accessor lives next to the `thread_local!` it casts back to.
#[repr(C)]
pub(crate) struct HotTls {
    // arena/block.rs
    pub(crate) arena: *mut u8,
    pub(crate) inline_state: *mut u8,
    // arena/page_meta/mod.rs
    pub(crate) page_generation_cache: *mut u8,
    pub(crate) page_generations: *mut u8,
    // gc/malloc.rs
    pub(crate) arena_free_list: *mut u8,
    pub(crate) arena_free_list_nonempty: *mut u8,
    // gc/barrier.rs
    pub(crate) birth_extra_flags: *mut u8,
    pub(crate) incremental_mark_valid_ptrs: *mut u8,
    pub(crate) incremental_mark_minor_only: *mut u8,
    /// `pheap::PERRY_PHEAP_STATES`. Generated code on Apple aarch64 reads it at
    /// [`HOT_TLS_PHEAP_STATES_OFFSET`].
    pub(crate) pheap_states: *mut u8,
    // Keep subsequent codegen-visible offsets until the S3 ABI update. This
    // inert word contains no pointer, owner key or layout record.
    _retired_layout_abi_padding: usize,
    // object/spill.rs
    pub(crate) learned_inline_fields: *mut u8,
    // gc/roots/temp_roots.rs
    pub(crate) temp_roots: *mut u8,
    // ------------------------------------------------------------------
    // Inline hot VALUES. A named pointer field and a generic slot both cost
    // TSD base → `HotTls` → slot pointer → value; a value that lives here is
    // one dependent load shorter (TSD base → `HotTls` → value), and on the
    // hottest probes — the write barrier's dirty-page cache on every
    // remembered store, the prototype rows on every indexed array write, the
    // box-pointer caches on every boxed-local read — that load was the
    // measurable part. Only small `Copy` values with a `const` initial state
    // belong here; anything needing `Drop` stays a slot.
    // ------------------------------------------------------------------
    /// `agent_ptrs::PERRY_AGENT_PTRS` — this thread's per-agent pointer block.
    /// Generated code on Apple aarch64 reads it at the fixed byte offset
    /// [`HOT_TLS_AGENT_PTRS_OFFSET`] (`perry-codegen/src/expr/agent_ptr.rs`),
    /// so it is the FIRST inline value, where only fixed-size fields precede
    /// it: an array sized by a tunable constant (the prototype rows,
    /// the box caches, the generic slots) must never come before a field
    /// whose offset generated code bakes in.
    pub(crate) agent_ptrs: Cell<*mut u8>,
    /// `gc::barrier::mark_dirty_external_slot_page` — the last `(page, header)`
    /// pair recorded in `EXTERNAL_DIRTY_SLOT_PAGES` (`usize::MAX` = none).
    /// Same invariant discipline as the inline-slot cache: valid exactly while
    /// the pair is still recorded, cleared wherever a pair is removed.
    pub(crate) last_external_dirty_page: Cell<usize>,
    pub(crate) last_external_dirty_header: Cell<usize>,
    /// `array::prototype_addr` — this thread's memoized intrinsic prototype
    /// addresses, `usize::MAX` = not yet computed. Rewritten by the
    /// collector's root scan like the slot it replaced.
    pub(crate) prototype_addrs: [Cell<usize>; INLINE_PROTOTYPE_ADDR_ROWS],
    /// Generic slots, one per [`crate::perry_thread_local`] declaration that
    /// this thread has resolved at least once. Kept at its established offset
    /// so the named fields and inline values above do not move.
    slots: [Cell<*mut u8>; HOT_SLOT_CAPACITY],
    /// `gc::roots::RUNTIME_HANDLE_STACK`. Appended after the generic slots so
    /// none of the offsets consumed by generated code move (#9183).
    pub(crate) runtime_handle_stack: Cell<*mut u8>,
    // ------------------------------------------------------------------
    // NATIVE statics. The addresses of the const-initialised, non-dropping
    // `#[thread_local]` statics that per-operation runtime paths read (the
    // agent's shape, commit, layout-image and identity-word directories).
    // On ELF such a static is one thread-pointer-relative load and needs no
    // cache; on Darwin it is a `_tlv_get_addr` call per function that names
    // it (2026-12-19: 20% of the remaining `_tlv_get_addr` samples of a
    // three.js frame, from the method-call and own-key probes). Read through
    // [`crate::native_tls_addr`], which takes this cache only where it is
    // published and the static itself everywhere else. Appended last, so no
    // offset generated code consumes moves.
    // ------------------------------------------------------------------
    pub(crate) agent_shape_dir: *mut u8,
    pub(crate) agent_commit: *mut u8,
    pub(crate) agent_layout_image: *mut u8,
    pub(crate) agent_word_dir: *mut u8,
    pub(crate) typed_array_prototypes: *mut u8,
    pub(crate) builtin_prototype_nodes: *mut u8,
    pub(crate) pheap_heap: *mut u8,
}

/// Byte offsets generated code hard-codes into its inline hot-cache access
/// (`perry-codegen/src/expr/hot_tls.rs`, Apple aarch64 only). Pinned here
/// with `offset_of!` so a field reorder fails to compile instead of silently
/// reading the wrong cell. The values are LP64's: codegen emits no inline
/// path on ILP32 (arm64_32, wasm32).
/// `HotTls::agent_ptrs` (`perry-abi`), read by generated code on Apple aarch64.
pub use crate::codegen_abi::HOT_TLS_AGENT_PTRS_OFFSET;
/// `HotTls::pheap_states` (`perry-abi`), read by generated code on Apple aarch64.
pub use crate::codegen_abi::HOT_TLS_PHEAP_STATES_OFFSET;
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::offset_of!(HotTls, pheap_states) == HOT_TLS_PHEAP_STATES_OFFSET);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::offset_of!(HotTls, agent_ptrs) == HOT_TLS_AGENT_PTRS_OFFSET);
const _: () = assert!(std::mem::offset_of!(crate::arena::InlineArenaState, data) == 0);

/// Rows of [`HotTls::prototype_addrs`]; `array::prototype_addr` sizes its
/// builtin-name table from this.
pub(crate) const INLINE_PROTOTYPE_ADDR_ROWS: usize = 6;

impl HotTls {
    /// Read a claimed slot. `idx` must have passed the `< HOT_SLOT_CAPACITY`
    /// test that both sentinels fail.
    #[inline(always)]
    fn slot(&self, idx: u32) -> *mut u8 {
        debug_assert!((idx as usize) < HOT_SLOT_CAPACITY);
        // SAFETY: the caller checked the bound; this elides the panic path from
        // every hot read, which is the whole point of the check being a single
        // unsigned compare against a constant.
        unsafe { self.slots.get_unchecked(idx as usize).get() }
    }

    #[inline(always)]
    fn set_slot(&self, idx: u32, value: *mut u8) {
        debug_assert!((idx as usize) < HOT_SLOT_CAPACITY);
        // SAFETY: as `slot` above.
        unsafe { self.slots.get_unchecked(idx as usize).set(value) }
    }

    const EMPTY: Self = Self {
        arena: std::ptr::null_mut(),
        inline_state: std::ptr::null_mut(),
        page_generation_cache: std::ptr::null_mut(),
        page_generations: std::ptr::null_mut(),
        arena_free_list: std::ptr::null_mut(),
        arena_free_list_nonempty: std::ptr::null_mut(),
        birth_extra_flags: std::ptr::null_mut(),
        incremental_mark_valid_ptrs: std::ptr::null_mut(),
        incremental_mark_minor_only: std::ptr::null_mut(),
        _retired_layout_abi_padding: 0,
        learned_inline_fields: std::ptr::null_mut(),
        temp_roots: std::ptr::null_mut(),
        last_external_dirty_page: Cell::new(usize::MAX),
        last_external_dirty_header: Cell::new(usize::MAX),
        prototype_addrs: [const { Cell::new(usize::MAX) }; INLINE_PROTOTYPE_ADDR_ROWS],
        slots: [const { Cell::new(std::ptr::null_mut()) }; HOT_SLOT_CAPACITY],
        runtime_handle_stack: Cell::new(std::ptr::null_mut()),
        agent_ptrs: Cell::new(std::ptr::null_mut()),
        agent_shape_dir: std::ptr::null_mut(),
        agent_commit: std::ptr::null_mut(),
        agent_layout_image: std::ptr::null_mut(),
        agent_word_dir: std::ptr::null_mut(),
        typed_array_prototypes: std::ptr::null_mut(),
        builtin_prototype_nodes: std::ptr::null_mut(),
        pheap_heap: std::ptr::null_mut(),
        pheap_states: std::ptr::null_mut(),
    };
}

#[cfg(not(target_os = "android"))]
thread_local! {
    /// `const`-initialised on purpose: a lazily-initialised `thread_local!`
    /// pays a "has this been initialised / has this been dropped" check on
    /// every `.with()` **on top of** `_tlv_get_addr`, and registers a
    /// destructor. `HotTls` is plain pointers with no `Drop`, so the const
    /// form reduces the one remaining resolution to the bare thunk call.
    static HOT: UnsafeCell<HotTls> = const { UnsafeCell::new(HotTls::EMPTY) };
}

// Keep the cache in the pool too. It must outlive pooled value destructors,
// whose SlotGuard clears cached addresses while the pool is being torn down.
#[cfg(target_os = "android")]
static HOT: crate::tls_os_pool::LocalKey<UnsafeCell<HotTls>> =
    crate::tls_os_pool::LocalKey::new(|| UnsafeCell::new(HotTls::EMPTY));

/// Resolve every cached address for this thread. Cold: runs once per thread.
///
/// Each `…_hot_addr()` touches its own `thread_local!` exactly as any other
/// caller would, so a lazily-initialised one is initialised here instead of at
/// its first hot-path use. That is a move in when, not in what.
#[cold]
#[inline(never)]
fn fill(slots: *mut HotTls) {
    // Query the native stack before provider initialization maps arena memory.
    // On Linux pthread derives the main-thread bounds by scanning process maps;
    // the bounds are independent of these providers and their allocations.
    crate::stack_guard::publish_stack_limit();
    // SAFETY: `slots` is this thread's own cache; no other thread can observe
    // it and the runtime is single-threaded per arena.
    unsafe {
        (*slots).arena = crate::arena::arena_hot_addr();
        (*slots).inline_state = crate::arena::inline_state_hot_addr();
        (*slots).page_generation_cache = crate::arena::page_generation_cache_hot_addr();
        (*slots).page_generations = crate::arena::page_generations_hot_addr();
        (*slots).arena_free_list = crate::gc::arena_free_list_hot_addr();
        (*slots).arena_free_list_nonempty = crate::gc::arena_free_list_nonempty_hot_addr();
        (*slots).birth_extra_flags = crate::gc::birth_extra_flags_hot_addr();
        (*slots).incremental_mark_valid_ptrs = crate::gc::incremental_mark_valid_ptrs_hot_addr();
        (*slots).incremental_mark_minor_only = crate::gc::incremental_mark_minor_only_hot_addr();
        (*slots).learned_inline_fields = crate::object::learned_inline_fields_hot_addr();
        (*slots)
            .runtime_handle_stack
            .set(crate::gc::runtime_handle_stack_hot_addr());
        (*slots).agent_ptrs.set(crate::agent_ptrs::hot_addr());
        (*slots).agent_shape_dir = crate::object::shapes::agent_shape_dir_hot_addr();
        (*slots).agent_commit = crate::object::shapes::agent_commit_hot_addr();
        (*slots).agent_layout_image = crate::object::class_image::agent_layout_image_hot_addr();
        (*slots).agent_word_dir = crate::object::shapes::agent_word_dir_hot_addr();
        (*slots).typed_array_prototypes = crate::object::typed_array_chain::cells::hot_addr();
        (*slots).builtin_prototype_nodes = crate::object::layout_probe::nodes_hot_addr();
        (*slots).pheap_heap = crate::pheap::heap_hot_addr();
        (*slots).pheap_states = crate::pheap::states_hot_addr();
        // Last, and the field `hot()` tests: every other slot is already
        // written by the time this one is non-null, so a re-entrant call from
        // inside one of the providers above cannot observe a half-filled cache
        // as ready.
        (*slots).temp_roots = crate::gc::temp_roots_hot_addr();
    }
}

/// Resolve this thread's cache through the ordinary TLS accessor, filling it
/// on first use. One `_tlv_get_addr` on Darwin; a `local-exec` fixed offset on
/// targets whose TLS model does not need an accessor call at all.
#[inline(always)]
fn hot_via_tls() -> &'static HotTls {
    let slots = HOT.with(|cell| cell.get());
    // SAFETY: `HOT` is const-init with no `Drop`, so its storage is valid for
    // the whole life of the thread — see the module docs on lifetime.
    unsafe {
        if (*slots).temp_roots.is_null() {
            fill(slots);
        }
        &*slots
    }
}

/// Direct pthread thread-specific-data addressing, and the self-check that
/// keeps it honest. See the module docs for why this exists.
#[cfg(all(
    target_vendor = "apple",
    target_arch = "aarch64",
    target_pointer_width = "64"
))]
pub(crate) mod darwin_tsd {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// `KEY`'s "there is no direct path" value — either the key has not been
    /// created yet, or [`publish`]'s self-check rejected it.
    pub(super) const NO_KEY: usize = usize::MAX;

    /// The pthread key under which each thread publishes its `HotTls`
    /// address. Exported by name because generated code on this platform
    /// performs the same lookup inline (`perry-codegen/src/expr/hot_tls.rs`):
    /// load this key, `mrs tpidrro_el0`, index the TSD array, and read the
    /// cache — falling back to the runtime accessor when the key is
    /// [`NO_KEY`] or the slot is still null. The value is only ever written
    /// by [`ensure_key`] / [`disable`], exactly as before.
    #[unsafe(no_mangle)]
    pub static PERRY_HOT_TSD_KEY: AtomicUsize = AtomicUsize::new(NO_KEY);
    pub(super) use PERRY_HOT_TSD_KEY as KEY;

    /// Latched by [`disable`] so no later thread retries a path this process
    /// has already proven wrong.
    static DISABLED: AtomicBool = AtomicBool::new(false);

    /// Read thread-specific-data slot `slot` for the calling thread.
    ///
    /// `TPIDRRO_EL0` holds this thread's TSD base with the CPU number in the
    /// low three bits. Masking those off and indexing is precisely what
    /// `_os_tsd_get_direct` — and therefore `pthread_getspecific` — does, and
    /// what mimalloc (already linked into this runtime) does on this platform.
    ///
    /// # Safety
    /// `slot` must be a key returned by `pthread_key_create`, so that the index
    /// lands inside the thread's TSD array.
    #[inline(always)]
    pub(super) unsafe fn get(slot: usize) -> *mut u8 {
        let base: usize;
        // **NOT `pure`. This is load-bearing and was learned the hard way.**
        //
        // `options(pure, nomem)` is the obvious choice — masked of its
        // CPU-number bits the register is a per-thread constant, so `pure`
        // lets LLVM CSE the read across a whole function and hoist it out of
        // loops, and it costs one `mrs` per reader to give that up. It is also
        // **wrong**, and the first version of this change shipped it.
        //
        // `pure` promises the result depends only on the inputs, and this asm
        // has none — so LLVM is free to compute it once and reuse the value
        // anywhere in the function, *including across a point where execution
        // resumes on a different thread*. `perry-stdlib`'s async bridge is
        // exactly that shape: `hot()` is `#[inline(always)]` and LTO inlines it
        // into futures that tokio polls, so a hoisted thread pointer outlives
        // the thread it was read on. The observable was every `node:net` /
        // `node:http` server aborting with tokio's "there is no reactor
        // running" — five out of five runs, against five out of five clean on
        // `main`, and it did not reproduce in any unit test or in the whole
        // allocation-benchmark set. Deleting `pure` fixes it.
        //
        // The tempting counter-argument — that `@llvm.threadlocal.address` is
        // already `speculatable` and `memory(none)`, so a `thread_local!` read
        // had the same freedom — does not hold: on Darwin that intrinsic
        // lowers to a *call* through the TLV descriptor, which LLVM will not
        // hoist across arbitrary code. Replacing the call with inline asm is
        // what made the hoist possible, so this is a constraint introduced
        // here, not inherited.
        core::arch::asm!(
            "mrs {b}, tpidrro_el0",
            b = out(reg) base,
            options(nomem, nostack, preserves_flags)
        );
        // SAFETY: the caller guarantees `slot` is a live pthread key.
        unsafe { *((base & !0b111) as *const *mut u8).add(slot) }
    }

    /// Publish `value` as this thread's cache address, then prove the direct
    /// read agrees with what `pthread_setspecific` was handed.
    ///
    /// The check is the whole reason this is safe to ship: if a future OS ever
    /// moves the TSD array out from under `TPIDRRO_EL0`, the very first thread
    /// notices here and the process reverts to `_tlv_get_addr` for good. There
    /// is no path on which a mismatch turns into a wrong address being read on
    /// the allocation hot path.
    pub(super) fn publish(value: *mut u8) {
        if DISABLED.load(Ordering::Relaxed) {
            return;
        }
        let key = ensure_key();
        if key == NO_KEY {
            return;
        }
        // SAFETY: `key` came from `pthread_key_create` below.
        let rc = unsafe { libc::pthread_setspecific(key as libc::pthread_key_t, value.cast()) };
        // SAFETY: as above — and this is exactly the read `pthread_getspecific`
        // would perform for the same key on this thread.
        if rc != 0 || unsafe { get(key) } != value {
            disable(key);
        }
    }

    fn ensure_key() -> usize {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let mut key: libc::pthread_key_t = 0;
            // No destructor: the cache is the `HOT` thread-local's own storage,
            // owned by the TLS runtime. This key only borrows its address.
            // SAFETY: `key` is a live local for the duration of the call.
            if unsafe { libc::pthread_key_create(&mut key, None) } == 0 {
                KEY.store(key as usize, Ordering::Release);
            } else {
                DISABLED.store(true, Ordering::Relaxed);
            }
        });
        KEY.load(Ordering::Acquire)
    }

    #[cold]
    fn disable(key: usize) {
        DISABLED.store(true, Ordering::Relaxed);
        KEY.store(NO_KEY, Ordering::Release);
        // SAFETY: `key` came from `pthread_key_create`.
        unsafe {
            libc::pthread_setspecific(key as libc::pthread_key_t, std::ptr::null());
        }
    }

    /// Whether the direct path is live for this process.
    ///
    /// A gate that does not assert this is measuring nothing: `false` means
    /// every `hot()` is paying `_tlv_get_addr` again and the whole change is
    /// inert. `tls_hot::tests::direct_tsd_path_is_live` is that assertion.
    pub(crate) fn active() -> bool {
        KEY.load(Ordering::Relaxed) != NO_KEY
    }
}

/// Native-thread identity is the thread pointer (`%fs:0` on x86_64,
/// `tpidr_el0` on AArch64): distinct for every live thread, set before the
/// thread runs any code, and read by one instruction. Resolving it neither
/// fills the hot pointers nor adds a cached identity; arena mappings can use
/// it during allocator initialization and teardown. The write barrier's
/// owner test reads it on its hit path, which must stay a leaf: the address
/// of a `thread_local!` is a general-dynamic TLS access there, a call to the
/// register allocator even where the link relaxes it.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[inline(always)]
pub(crate) fn thread_identity() -> usize {
    unsafe extern "llvm-intrinsic" {
        #[link_name = "llvm.thread.pointer.p0"]
        fn llvm_thread_pointer() -> *const u8;
    }
    // SAFETY: reads the thread-pointer register; no memory access.
    unsafe { llvm_thread_pointer() as usize }
}

/// [`thread_identity`] wherever the Linux thread-pointer arm above does not
/// apply (Apple, Windows, other Linux arches): the address of existing const
/// TLS storage, equally distinct per live thread.
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
#[inline(always)]
pub(crate) fn thread_identity() -> usize {
    // The published cache is `HOT` itself, so both arms give one address.
    #[cold]
    #[inline(never)]
    fn unpublished() -> usize {
        HOT.with(|cell| cell.get() as usize)
    }
    match hot_if_published() {
        Some(slots) => std::ptr::from_ref(slots) as usize,
        None => unpublished(),
    }
}

/// Resolve, fill and publish this thread's cache. Cold: once per thread.
#[cfg(all(
    target_vendor = "apple",
    target_arch = "aarch64",
    target_pointer_width = "64"
))]
#[cold]
#[optimize(size)]
#[inline(never)]
fn hot_uncached() -> &'static HotTls {
    let slots = hot_via_tls();
    darwin_tsd::publish(slots as *const HotTls as *mut u8);
    slots
}

/// Return this thread's cache only after the Darwin direct-TSD path has
/// published it. Unlike [`hot`], this never resolves `HOT` and never calls
/// [`fill`], so initialization-sensitive users can safely fall back to their
/// own thread-local while the cache is being built (#9183).
#[cfg(all(
    target_vendor = "apple",
    target_arch = "aarch64",
    target_pointer_width = "64"
))]
#[inline(always)]
pub(crate) fn hot_if_published() -> Option<&'static HotTls> {
    let key = darwin_tsd::KEY.load(std::sync::atomic::Ordering::Relaxed);
    if key == darwin_tsd::NO_KEY {
        return None;
    }
    // SAFETY: `key` is a live pthread key. A non-null value was published
    // from this thread's const-initialized `HOT` after `fill` completed.
    let slots = unsafe { darwin_tsd::get(key) } as *mut HotTls;
    if slots.is_null() {
        None
    } else {
        Some(unsafe { &*slots })
    }
}

/// The published-cache shortcut is Darwin-specific. Other targets keep the
/// ordinary TLS path, where resolving a thread-local is already a fixed
/// offset and the extra cache indirection has no demonstrated benefit.
#[cfg(not(all(
    target_vendor = "apple",
    target_arch = "aarch64",
    target_pointer_width = "64"
)))]
#[inline(always)]
pub(crate) fn hot_if_published() -> Option<&'static HotTls> {
    None
}

/// Stop serving the named handle-stack pointer before its raw thread-local is
/// destroyed. The generic-slot form had this teardown protection through
/// `SlotGuard`; the named fast path must preserve it (#9183).
/// This thread's cache if [`fill`] has completed, **without** filling it.
///
/// For writers that can run inside `fill` itself. `fill` resolves the named
/// fields' thread-locals, so a lazily initialised one's initializer runs in
/// there — `Arena::new` for `ARENA` — and if that initializer reaches any
/// [`HotKey`] the ordinary way, [`hot`] sees the cache unfilled, re-enters
/// `fill`, and re-runs the same initializer until the stack runs out (#10698:
/// the trigger watermark's retirement on `ARENA_TOTAL_BYTES`'s first write).
///
/// `None` also means no `HotKey` has been resolved through the cache on this
/// thread yet, since every such access fills it first.
#[inline(always)]
pub(crate) fn hot_if_filled() -> Option<&'static HotTls> {
    if let Some(slots) = hot_if_published() {
        return Some(slots);
    }
    HOT.try_with(|cell| {
        let slots = cell.get();
        // SAFETY: as in `hot_via_tls`: `HOT` is const-init with no `Drop`.
        unsafe { (!(*slots).temp_roots.is_null()).then(|| &*slots) }
    })
    .ok()
    .flatten()
}

#[inline(always)]
pub(crate) fn unpublish_runtime_handle_stack() {
    // Teardown is cold. Clear the cache without filling it. Android's pooled
    // cache may already be destroyed, which also makes it unpublished.
    let _ = HOT.try_with(|cell| unsafe {
        (*cell.get()).runtime_handle_stack.set(std::ptr::null_mut());
    });
}

/// The per-thread address cache. On Apple aarch64 this is an `mrs` plus two
/// loads with no call at all; elsewhere it is the single TLS access the field
/// cache already collapsed the whole allocation path down to.
#[cfg(all(
    target_vendor = "apple",
    target_arch = "aarch64",
    target_pointer_width = "64"
))]
#[inline(always)]
pub(crate) fn hot() -> &'static HotTls {
    if let Some(slots) = hot_if_published() {
        return slots;
    }
    hot_uncached()
}

/// The per-thread address cache. One TLS access for every thread-local it
/// covers.
#[cfg(not(all(
    target_vendor = "apple",
    target_arch = "aarch64",
    target_pointer_width = "64"
)))]
#[inline(always)]
pub(crate) fn hot() -> &'static HotTls {
    hot_via_tls()
}

/// The address of a const-initialised, non-dropping `#[thread_local]` static
/// of the runtime, as `*const T`, without a TLV call on Darwin.
///
/// `$static` is the static, `$ty` its type and `|hot| $read` names the field of
/// this thread's [`HotTls`] that `fill` wrote the static's address into. It is
/// spelled like a closure but expanded in place: a function-pointer call here
/// would be an indirect call in every reader, which the GC-effect call graph
/// must treat as reaching any address-taken function.
///
/// * Apple aarch64: the published cache (`mrs` + loads, no call) once this
///   thread has filled and published it; before that, after a failed direct-TSD
///   self-check, and inside `fill` itself, the static through an out-of-line
///   resolver. Out of line on purpose: a TLV address computation is `readnone`
///   to LLVM, so an inlined fallback is hoisted out of the guard above it and
///   runs on every call (`gc::roots::runtime_handles` measured exactly that).
/// * Everywhere else: the static itself, which ELF's initial-exec/local-exec
///   models already reach with one thread-pointer-relative address.
///
/// Both arms answer the same address: the cache holds this thread's address
/// of the very same static (`tests::cached_addresses_match_thread_locals`), and
/// a const-initialised static with no destructor lives as long as the thread,
/// exactly as `HOT` does. So the static stays per thread, and every agent
/// thread reads its own.
#[doc(hidden)]
#[macro_export]
macro_rules! native_tls_addr {
    ($static:path, $ty:ty, |$hot:ident| $read:expr) => {{
        #[cfg(all(
            target_vendor = "apple",
            target_arch = "aarch64",
            target_pointer_width = "64"
        ))]
        let addr: *const $ty = {
            #[cold]
            #[inline(never)]
            fn unpublished() -> *const $ty {
                ::core::ptr::addr_of!($static)
            }
            match $crate::tls_hot::hot_if_published() {
                Some($hot) => {
                    let field: *mut u8 = $read;
                    field as *const $ty
                }
                None => unpublished(),
            }
        };
        #[cfg(not(all(
            target_vendor = "apple",
            target_arch = "aarch64",
            target_pointer_width = "64"
        )))]
        let addr: *const $ty = ::core::ptr::addr_of!($static);
        addr
    }};
}

// ---------------------------------------------------------------------------
// Generic slots: the same collapse, without a list anyone has to maintain.
// ---------------------------------------------------------------------------

/// The process-wide slot index for one [`crate::perry_thread_local`]
/// declaration.
///
/// Claimed once, on the first thread that resolves the declaration, and stable
/// for the life of the process — so every thread finds the same declaration at
/// the same index in its own cache.
pub struct SlotId(std::sync::atomic::AtomicU32, &'static str);

impl SlotId {
    pub const fn new() -> Self {
        Self::named("")
    }

    #[doc(hidden)]
    pub const fn named(name: &'static str) -> Self {
        Self(std::sync::atomic::AtomicU32::new(SLOT_UNASSIGNED), name)
    }

    /// The declaration's name; empty for an anonymous one.
    fn name(&self) -> &'static str {
        self.1
    }

    /// The claimed index, or a sentinel `>= HOT_SLOT_CAPACITY`.
    ///
    /// Relaxed is sufficient: the index is a pure allocation decision, and the
    /// *pointer* it selects is per-thread and published by that same thread.
    #[inline(always)]
    fn raw(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Claim this declaration's index, once per process.
    ///
    /// Under a mutex rather than a bare `fetch_add` because a lost race would
    /// *leak* the index it lost with: eight `parallelMap` workers first-touching
    /// the same declaration together would burn eight slots for one declaration,
    /// and `HOT_SLOT_CAPACITY` is sized for declarations, not for declarations
    /// times threads.
    #[cold]
    #[inline(never)]
    fn claim(&self) -> u32 {
        use std::sync::atomic::Ordering;
        maybe_install_stats_hook();
        let current = self.0.load(Ordering::Relaxed);
        if current != SLOT_UNASSIGNED {
            return current;
        }
        let idx = unsafe {
            js_tls_hot_claim_slot(self.1.as_ptr(), self.1.len(), self as *const Self as usize)
        };
        self.0.store(idx, Ordering::Relaxed);
        idx
    }
}

impl Default for SlotId {
    fn default() -> Self {
        Self::new()
    }
}

/// Declarations compiled into this image get their slot index at link time.
///
/// Every [`crate::perry_thread_local`] static is placed in one link section, so a
/// declaration's index is its ordinal in that section: its address minus the
/// section's start, over the entry size. Nothing is looked up or registered, and
/// every thread finds a declaration at the same index in its own cache for the
/// same reason as before: one index per declaration for the life of the process.
///
/// Only a declaration that is *not* in this image's section is claimed by name:
/// one in another provider image (a separately built copy of the runtime that
/// shares this cache through the interposed [`js_tls_hot_claim_slot`]), and an
/// anonymous or hand-built [`SlotId`]. A provider's declaration that this image
/// also declares under the same name gets this image's ordinal, so both copies
/// still share one slot; any other takes the next index after the section's.
#[cfg(any(
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_vendor = "apple"
))]
mod linked {
    use super::SlotId;

    // Only the bounds' addresses cross the linker boundary, never a `SlotId`.
    #[allow(improper_ctypes)]
    #[cfg(not(target_vendor = "apple"))]
    unsafe extern "C" {
        #[link_name = "__start_perry_tls_slots"]
        static START: SlotId;
        #[link_name = "__stop_perry_tls_slots"]
        static STOP: SlotId;
    }
    #[allow(improper_ctypes)]
    #[cfg(target_vendor = "apple")]
    unsafe extern "C" {
        #[link_name = "\u{1}section$start$__DATA$__perry_tls"]
        static START: SlotId;
        #[link_name = "\u{1}section$end$__DATA$__perry_tls"]
        static STOP: SlotId;
    }

    /// Keeps the section, and so the two linker-defined bounds, alive even when
    /// no declaration is linked in.
    #[used]
    #[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = "perry_tls_slots"))]
    #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_tls"))]
    static ANCHOR: SlotId = SlotId::named("tls_hot::anchor");

    /// This image's declarations, in link order.
    pub(super) fn entries() -> &'static [SlotId] {
        // SAFETY: the linker defines both bounds around the section, whose
        // entries are all `SlotId`-sized and aligned (`HotKey` is `repr(C)`
        // with the `SlotId` first and only zero-sized fields after it, which
        // the declaration macros assert).
        unsafe {
            let lo = &raw const START;
            let hi = &raw const STOP;
            std::slice::from_raw_parts(lo, hi.offset_from(lo) as usize)
        }
    }
}

/// Platforms without section bounds claim everything by name.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_vendor = "apple"
)))]
mod linked {
    use super::SlotId;
    pub(super) fn entries() -> &'static [SlotId] {
        &[]
    }
}

/// The link-time index of the declaration whose [`SlotId`] lives at `addr`, if
/// it is one of this image's.
fn linked_ordinal(addr: usize) -> Option<usize> {
    let entries = linked::entries();
    let lo = entries.as_ptr() as usize;
    let off = addr.checked_sub(lo)?;
    let size = std::mem::size_of::<SlotId>();
    (off < std::mem::size_of_val(entries) && off % size == 0).then(|| off / size)
}

/// The first index handed out by name: just past this image's link-time ones.
fn name_base() -> usize {
    linked::entries().len().min(HOT_SLOT_CAPACITY)
}

/// A link-time index as the slot value: past the cache is an overflow.
fn ordinal_slot(ordinal: usize) -> u32 {
    if ordinal < HOT_SLOT_CAPACITY {
        ordinal as u32
    } else {
        SLOT_OVERFLOW
    }
}

/// Names claimed by declarations that are not in this image's section.
static CLAIM_LOCK: std::sync::Mutex<std::collections::BTreeMap<Vec<u8>, u32>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The provider images share HotTls, so slot identities must be shared too.
/// Use a C entry point for preemption even when separate runtime builds have
/// different Rust crate hashes. Names identify declarations, never TLS values.
///
/// `anonymous` is the address of the declaration's [`SlotId`]. One in this
/// image's link section answers with its ordinal and touches no table; any
/// other (see [`linked`]) is claimed by name.
///
/// # Safety
/// For a nonempty name, `name` must point to `len` readable bytes. A name must
/// identify the same thread-local declaration (and value type) in every image.
/// For an anonymous declaration, `anonymous` must be its unique static address.
#[unsafe(no_mangle)]
#[inline(never)] // Calls must remain interposable across provider images.
pub unsafe extern "C" fn js_tls_hot_claim_slot(
    name: *const u8,
    len: usize,
    anonymous: usize,
) -> u32 {
    if let Some(ordinal) = linked_ordinal(anonymous) {
        return ordinal_slot(ordinal);
    }
    let key = if len == 0 {
        anonymous_claim_key(anonymous)
    } else {
        let bytes = std::slice::from_raw_parts(name, len);
        if let Some(ordinal) = linked::entries()
            .iter()
            .position(|e| e.name().as_bytes() == bytes)
        {
            return ordinal_slot(ordinal);
        }
        bytes.to_vec()
    };
    let mut slots = CLAIM_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(&idx) = slots.get(&key) {
        return idx;
    }
    let idx = name_base() + slots.len();
    if idx >= HOT_SLOT_CAPACITY {
        return SLOT_OVERFLOW;
    }
    slots.insert(key, idx as u32);
    idx as u32
}

/// `anonymous:<address in decimal>`, the claim key of an unnamed declaration.
/// Digits by hand rather than `format!`: this runs on every key's first touch,
/// and `core::fmt` dispatches through `dyn Write`, which nothing reading the
/// object code can follow.
fn anonymous_claim_key(address: usize) -> Vec<u8> {
    const PREFIX: &[u8] = b"anonymous:";
    let mut digits = [0u8; 20]; // u64::MAX has 20 decimal digits
    let mut start = digits.len();
    let mut rest = address;
    loop {
        start -= 1;
        digits[start] = b'0' + (rest % 10) as u8;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    let mut key = Vec::with_capacity(PREFIX.len() + digits.len() - start);
    key.extend_from_slice(PREFIX);
    key.extend_from_slice(&digits[start..]);
    key
}

/// The index the next by-name claim receives: every index handed out by name
/// is below it. A claim record (`claims_in_order`) is cut at such a value.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn js_tls_hot_claimed_slots() -> u32 {
    (name_base() + CLAIM_LOCK.lock().unwrap_or_else(|p| p.into_inner()).len()) as u32
}

/// How many declarations have claimed a slot in this process: those of this
/// image's section that have been touched, and those claimed by name.
pub fn claimed_slots() -> u32 {
    let linked = linked::entries()
        .iter()
        .filter(|e| e.raw() != SLOT_UNASSIGNED)
        .count();
    let named = CLAIM_LOCK.lock().unwrap_or_else(|p| p.into_inner()).len();
    (linked + named) as u32
}

/// How many slots *this thread* has populated.
pub fn published_slots() -> usize {
    hot().slots.iter().filter(|s| !s.get().is_null()).count()
}

/// `PERRY_TLS_HOT_STATS=1` — print, at process exit, what this mechanism
/// actually did.
///
/// This exists so a budget gate can assert its subject was LIVE rather than
/// merely quiet. `_tlv_get_addr` reading 0% is the *same observation* whether
/// the cache carried the program's thread-locals or the program simply never
/// resolved one, and #7469's history is that the second case shipped as a pass
/// three times. The line reports:
///
/// * `claimed` — declarations that took a slot process-wide. A program that
///   exercises paths outside the seventeen named fields drives this well past
///   zero; a program that does not, does not.
/// * `published` — slots this thread actually filled.
/// * `direct_tsd` — whether `hot()` is the `mrs`-plus-two-loads path. `0`
///   means the self-check rejected direct addressing and every access is
///   paying `_tlv_get_addr` again, i.e. the whole mechanism is inert.
fn maybe_install_stats_hook() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        if !matches!(
            std::env::var("PERRY_TLS_HOT_STATS").as_deref(),
            Ok("1") | Ok("on") | Ok("true")
        ) {
            return;
        }
        extern "C" fn report() {
            #[cfg(all(
                target_vendor = "apple",
                target_arch = "aarch64",
                target_pointer_width = "64"
            ))]
            let direct = u8::from(darwin_tsd::active());
            #[cfg(not(all(
                target_vendor = "apple",
                target_arch = "aarch64",
                target_pointer_width = "64"
            )))]
            let direct = 0u8;
            eprintln!(
                "[tls-hot] claimed={} published={} capacity={} direct_tsd={}",
                claimed_slots(),
                published_slots(),
                HOT_SLOT_CAPACITY,
                direct,
            );
        }
        // SAFETY: `report` is `extern "C"`, takes nothing and returns nothing.
        unsafe {
            libc::atexit(report);
        }
    });
}

/// The storage a [`crate::perry_thread_local`] declaration actually owns.
///
/// `GUARD` is `needs_drop::<T>() as usize`, filled in by the macro at each
/// declaration, and it is the whole reason this is a const-generic type rather
/// than a plain struct.
///
/// * `T` owns something (`RefCell<HashMap<…>>`): `GUARD == 1`. The array's
///   element runs first — fields drop in declaration order, and `guard` is
///   declared first — so this thread's cached address is un-published *before*
///   `inner` is destroyed. A later access finds a null slot, falls back to the
///   real `thread_local!`, and gets std's "accessed during or after
///   destruction" panic instead of reading a dropped `HashMap`. The named-field
///   cache above has no such hook; this is strictly safer than it.
/// * `T` owns nothing (`Cell<u64>`): `GUARD == 0`. A zero-length array has no
///   drop glue, so `HotCell` has none either: no destructor is registered, the
///   `const`-init fast path in std is preserved, and a value that could always
///   be read during teardown still can be. Caching cannot make it dangle
///   because there is nothing to destroy.
pub struct HotCell<T: 'static, const GUARD: usize> {
    guard: [SlotGuard; GUARD],
    inner: T,
}

impl<T: 'static, const GUARD: usize> HotCell<T, GUARD> {
    pub const fn new(inner: T) -> Self {
        Self {
            guard: [const { SlotGuard::new() }; GUARD],
            inner,
        }
    }

    /// The address the cache stores: the *value*, so [`HotKey`] never has to
    /// know this type's layout — or its `GUARD`.
    #[doc(hidden)]
    pub fn value_addr(&self) -> *mut u8 {
        &self.inner as *const T as *mut u8
    }

    /// Tell the teardown guard, if there is one, which slot to un-publish.
    #[doc(hidden)]
    pub fn arm_guard(&self, idx: u32) {
        if let Some(guard) = self.guard.first() {
            guard.idx.set(idx);
        }
    }
}

/// The value of an expression-form [`crate::perry_thread_local`] before and
/// after its first touch: `None` until the declaration's resolver runs its
/// initialiser ([`HotCell::lazy_value_addr`]). It has drop glue exactly when
/// `T` has, so the declaration's `GUARD` and destructor are unchanged.
#[doc(hidden)]
pub struct LazySlot<T>(UnsafeCell<Option<T>>);

impl<T> LazySlot<T> {
    pub const fn empty() -> Self {
        Self(UnsafeCell::new(None))
    }
}

impl<T: 'static, const GUARD: usize> HotCell<LazySlot<T>, GUARD> {
    /// The address of this thread's value, made by `init` on the first touch.
    ///
    /// As with std's lazy storage, an initialiser that touched the same
    /// declaration (and so filled it) is overwritten by the outer value; the
    /// address stays the same, so an address it published still names it.
    #[doc(hidden)]
    pub fn lazy_value_addr(&self, init: impl FnOnce() -> T) -> *mut u8 {
        let slot = self.inner.0.get();
        // SAFETY: the calling thread's own storage; no reference into the
        // slot is held across `init`, which may touch it again.
        unsafe {
            if (*slot).is_none() {
                let value = init();
                drop((*slot).replace(value));
            }
            match &mut *slot {
                Some(value) => value as *mut T as *mut u8,
                None => std::hint::unreachable_unchecked(),
            }
        }
    }
}

/// Nulls this thread's cached pointer when the value it points into is about
/// to be destroyed.
struct SlotGuard {
    idx: Cell<u32>,
}

impl SlotGuard {
    const fn new() -> Self {
        Self {
            idx: Cell::new(SLOT_UNASSIGNED),
        }
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        let idx = self.idx.get();
        if (idx as usize) < HOT_SLOT_CAPACITY {
            hot().set_slot(idx, std::ptr::null_mut());
        }
    }
}

/// How one [`crate::perry_thread_local`] declaration resolves its storage.
///
/// The macro implements this on a type of its own per declaration (an empty
/// `enum` sharing the static's name), so each key's cold path calls *its own*
/// resolver directly. A function pointer here would fold every key's cold path
/// into one body with one indirect call, and nothing reading the object code
/// could tell which initializer runs behind it.
pub trait HotResolve: 'static {
    /// Resolve this thread's storage the ordinary way, arm its teardown guard
    /// with `idx` (drop-free storage has none) and return the address of its
    /// *value*. Cold path only: never called once the slot is populated.
    /// Single-threaded wasm has no slots, so there it is every access
    /// ([`single_thread`]).
    fn resolve(idx: u32) -> Result<*mut u8, AccessError>;
}

/// A thread-local whose address is cached in this thread's [`HotTls`].
///
/// `with` and `try_with` accept the same closures as `std::thread::LocalKey`.
/// Android uses the pooled backend's [`AccessError`]; other platforms retain
/// std's exact error type.
#[repr(C)] // `slot` first: a declaration's address is its `SlotId`'s (see `linked`)
pub struct HotKey<T: 'static, R: HotResolve> {
    // Each declaration owns its claim; embedding it avoids a second static
    // allocation and relocation while its address remains stable for life.
    slot: SlotId,
    _not_send: std::marker::PhantomData<*const T>,
    _resolver: std::marker::PhantomData<fn() -> R>,
}

// SAFETY: exactly `LocalKey`'s argument. `HotKey` is a handle, not storage:
// every path through it resolves the *calling* thread's own cell, so no `T` is
// ever observed from a thread other than the one that owns it.
unsafe impl<T: 'static, R: HotResolve> Sync for HotKey<T, R> {}

/// This thread's cached value address for `slot`, or null when the slot is
/// unclaimed, past the cache or not yet published on this thread.
#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
#[inline(always)]
fn cached(slot: &SlotId) -> *mut u8 {
    let idx = slot.raw();
    if (idx as usize) < HOT_SLOT_CAPACITY {
        hot().slot(idx)
    } else {
        std::ptr::null_mut()
    }
}

/// `value` is this thread's `T`, published by one declaration in one of the
/// compatible provider images sharing the cache.
///
/// # Safety
/// `value` must have come from the slot or the resolver of a key whose value
/// type is `T`. That is what makes the cross-cast the module docs warn about
/// impossible here: [`crate::perry_thread_local`] generates the storage, the
/// resolver and the key's `T` from one declaration, so there is no
/// hand-written pairing left to get wrong.
#[inline(always)]
unsafe fn value_of<T: 'static>(value: *mut u8) -> &'static T {
    // SAFETY: the caller guarantees provenance; the value outlives this
    // thread's use of it (see the `SlotGuard` note on destruction).
    unsafe { &*(value as *const T) }
}

/// Claim the shared declaration slot, reuse any published storage, or resolve
/// through the real `thread_local!` and publish it for this thread.
#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
#[cold]
#[inline(never)]
fn resolve_and_cache<R: HotResolve>(slot: &'static SlotId) -> Result<*mut u8, AccessError> {
    // Claim before resolving storage: another provider can already have
    // published this declaration in the shared cache. Do not construct or
    // overwrite a second copy. The claim lock is released before any TLS
    // initializer runs, so nested first touches remain safe.
    let mut idx = slot.raw();
    if idx == SLOT_UNASSIGNED {
        idx = slot.claim();
    }
    if (idx as usize) < HOT_SLOT_CAPACITY {
        let cached = hot().slot(idx);
        if !cached.is_null() {
            return Ok(cached);
        }
    }
    // Resolution also arms the storage's guard. After publication any
    // thread-teardown must un-publish the address before destroying it.
    let value = R::resolve(idx)?;
    if (idx as usize) < HOT_SLOT_CAPACITY {
        hot().set_slot(idx, value);
    }
    Ok(value)
}

#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
#[cold]
#[inline(never)]
fn expect_live<T: 'static>(cell: Result<*mut u8, AccessError>) -> &'static T {
    let cell = cell.expect("cannot access a Perry thread-local during or after thread destruction");
    // SAFETY: `cell` came from the key's own resolver (see `value_of`).
    unsafe { value_of(cell) }
}

impl<T: 'static, R: HotResolve> HotKey<T, R> {
    #[doc(hidden)]
    pub const fn new(slot: SlotId) -> Self {
        Self {
            slot,
            _not_send: std::marker::PhantomData,
            _resolver: std::marker::PhantomData,
        }
    }

    /// This declaration's claimed slot index, or a sentinel
    /// `>= HOT_SLOT_CAPACITY` if it has none. Liveness instrumentation: a test
    /// that does not check this passes identically when the cache is inert.
    #[doc(hidden)]
    pub fn slot_index(&'static self) -> u32 {
        self.slot.raw()
    }
}

#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
impl<T: 'static, R: HotResolve> HotKey<T, R> {
    /// Borrow this thread's value.
    ///
    /// The fast path is: one load of the declaration's index, the [`hot`]
    /// cache (an `mrs` plus two loads on Apple aarch64, CSE'd across the whole
    /// enclosing function), one load from the slot array. No call, so no
    /// caller-saved register is clobbered at the site.
    #[inline(always)]
    pub fn with<F, U>(&'static self, f: F) -> U
    where
        F: FnOnce(&T) -> U,
    {
        f(self.get())
    }

    /// As [`HotKey::with`], but reports rather than panics when this thread's
    /// value is being or has been destroyed.
    #[inline(always)]
    pub fn try_with<F, U>(&'static self, f: F) -> Result<U, AccessError>
    where
        F: FnOnce(&T) -> U,
    {
        #[cfg(target_os = "android")]
        if crate::tls_os_pool::is_destroyed() {
            return Err(AccessError);
        }
        let mut cell = cached(&self.slot);
        if cell.is_null() {
            cell = resolve_and_cache::<R>(&self.slot)?;
        }
        // SAFETY: see `value_of`.
        Ok(f(unsafe { value_of(cell) }))
    }

    #[inline(always)]
    fn get(&'static self) -> &'static T {
        let cell = cached(&self.slot);
        if !cell.is_null() {
            // SAFETY: see `value_of`.
            return unsafe { value_of(cell) };
        }
        self.get_slow()
    }

    #[cold]
    #[inline(never)]
    fn get_slow(&'static self) -> &'static T {
        expect_live(resolve_and_cache::<R>(&self.slot))
    }

    /// A handle to this key that does not name its resolver type, for holders
    /// that pick one of several keys at run time. Its cold path is a call
    /// through a pointer to this key's own `resolve_and_cache`.
    pub const fn erase(&'static self) -> HotRef<T> {
        HotRef {
            slot: &self.slot,
            resolve: resolve_and_cache::<R>,
            _not_send: std::marker::PhantomData,
        }
    }
}

/// A [`HotKey`] with its resolver type erased: same fast path, but the cold
/// path calls the key's `resolve_and_cache` through a function pointer.
#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
pub struct HotRef<T: 'static> {
    slot: &'static SlotId,
    resolve: fn(&'static SlotId) -> Result<*mut u8, AccessError>,
    _not_send: std::marker::PhantomData<*const T>,
}

#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
impl<T: 'static> Clone for HotRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}
#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
impl<T: 'static> Copy for HotRef<T> {}

// SAFETY: as for `HotKey`: a handle that only ever resolves the calling
// thread's own cell.
#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
unsafe impl<T: 'static> Sync for HotRef<T> {}

#[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
impl<T: 'static> HotRef<T> {
    /// As [`HotKey::with`].
    #[inline(always)]
    pub fn with<F, U>(&self, f: F) -> U
    where
        F: FnOnce(&T) -> U,
    {
        f(self.get())
    }

    #[inline(always)]
    fn get(&self) -> &'static T {
        let cell = cached(self.slot);
        if !cell.is_null() {
            // SAFETY: see `value_of`.
            return unsafe { value_of(cell) };
        }
        self.get_slow()
    }

    #[cold]
    #[inline(never)]
    fn get_slow(&self) -> &'static T {
        expect_live((self.resolve)(self.slot))
    }

    #[doc(hidden)]
    pub fn slot_index(&self) -> u32 {
        self.slot.raw()
    }
}

/// Declare a thread-local that is on the fast path **by default**.
///
/// Same syntax as `std::thread_local!`, same `with` / `try_with` at every call
/// site — the only difference is that the address of the value lands in this
/// thread's [`HotTls`] cache, so reads cost loads instead of a `_tlv_get_addr`
/// call on Darwin.
///
/// # Why this is the default rather than an allowlist
///
/// The named fields at the top of this file are an opt-in list of seventeen,
/// curated against whichever workload was profiled last. Every hot path the
/// list did not anticipate silently paid full price: `churn` read 0% of
/// `_tlv_get_addr` for months while `asyncpipe` — Map/Set registries, buffer
/// brands, descriptor state, none of them on the list — paid 20.5%. Adding a
/// field took four manual steps including a hand-written test, which does not
/// scale to ~520 declarations and, worse, gets the *default* wrong: forgetting
/// the steps produces a working slow path rather than a build error.
///
/// Here there is nothing to wire. The declaration generates its own storage,
/// its own resolver and its own [`HotKey`], so a mis-pairing of slot and type —
/// the hazard the untyped named slots need `cached_addresses_match_thread_locals`
/// to catch — cannot be expressed.
///
/// # Forms
///
/// ```ignore
/// crate::perry_thread_local! {
///     static COUNTER: Cell<u64> = const { Cell::new(0) };
///     static REGISTRY: RefCell<HashMap<usize, u32>> = RefCell::new(HashMap::new());
/// }
/// ```
///
/// Both forms behave exactly as `std::thread_local!`'s do, including whether a
/// destructor is registered: the teardown guard is present iff
/// `needs_drop::<T>()`, so a `Cell<u64>` keeps std's drop-free `const` path and
/// a `RefCell<HashMap<…>>` gets un-published before it is destroyed.
#[macro_export]
macro_rules! perry_thread_local {
    () => {};

    // `= const { ... }`
    ($(#[$($attr:tt)*])* $vis:vis static $name:ident: $t:ty = const $init:block; $($rest:tt)*) => {
        $crate::__perry_thread_local_one! { [$(#[$($attr)*])*] $vis $name, $t, const $init }
        $crate::perry_thread_local!($($rest)*);
    };

    // `= expr`
    ($(#[$($attr:tt)*])* $vis:vis static $name:ident: $t:ty = $init:expr_2021; $($rest:tt)*) => {
        $crate::__perry_thread_local_one! { [$(#[$($attr)*])*] $vis $name, $t, expr ($init) }
        $crate::perry_thread_local!($($rest)*);
    };
}

/// One declaration. Split out only so the two init forms share everything but
/// the line that hands the initialiser to `std::thread_local!`.
///
/// Three items per declaration: the static (value namespace), a `union` of
/// the same name (type namespace only) that names its resolver in the static's
/// type, and an anonymous `const` holding the storage and the
/// resolver impl. The union and the const carry only the declaration's `cfg`
/// attributes; the other attributes (docs) stay on the static, whose section
/// is the slot section's (see [`__perry_linked_slot`]).
#[doc(hidden)]
#[macro_export]
macro_rules! __perry_thread_local_one {
    ([$($attrs:tt)*] $vis:vis $name:ident, $t:ty, $($init:tt)+) => {
        $crate::__perry_thread_local_cfg! { [$($attrs)*] []
            #[doc(hidden)]
            #[allow(non_camel_case_types, dead_code)]
            $vis union $name {
                _none: (),
            }
        }
        $crate::__perry_thread_local_cfg! { [$($attrs)*] []
            const _: () = {
                $crate::__perry_thread_local_resolver! { $name, $t, $($init)+ }
            };
        }
        $crate::__perry_linked_slot! {
            $($attrs)*
            $vis static $name: $crate::tls_hot::HotKey<$t, $name> =
                // Module/name alone collide for function-local declarations.
                // Avoid file!(): Cargo can use relative vs absolute source paths
                // for the same crate in workspace and standalone provider builds.
                $crate::tls_hot::HotKey::new($crate::tls_hot::SlotId::named(concat!(
                    module_path!(), "::", stringify!($name), "@", line!(), ":", column!()
                )));
        }
    };
}

/// A [`HotKey`] static placed in the link section whose ordinals are the slot
/// indices (see `tls_hot::linked`). Every declaration of a key goes through
/// this, the hand-written ones included.
///
/// That section is the key's only one, on every target. A declaration that
/// names its own would give the static two `link_section`s; rustc keeps the
/// first, so the key would leave this image's slot section and be claimed by
/// name. The key holds a [`SlotId`](crate::tls_hot::SlotId) and no code
/// pointer, so where it lives keeps nothing else linked: no declaration needs
/// a section of its own, and naming one is a compile error.
#[doc(hidden)]
#[macro_export]
macro_rules! __perry_linked_slot {
    (@no_section) => {};
    (@no_section #[link_section $($a:tt)*] $($rest:tt)*) => {
        $crate::__perry_linked_slot! { @named_section }
    };
    (@no_section #[unsafe(link_section $($a:tt)*)] $($rest:tt)*) => {
        $crate::__perry_linked_slot! { @named_section }
    };
    (@no_section #[cfg_attr($c:meta, link_section $($a:tt)*)] $($rest:tt)*) => {
        $crate::__perry_linked_slot! { @named_section }
    };
    (@no_section #[cfg_attr($c:meta, unsafe(link_section $($a:tt)*))] $($rest:tt)*) => {
        $crate::__perry_linked_slot! { @named_section }
    };
    (@no_section #[$($other:tt)*] $($rest:tt)*) => {
        $crate::__perry_linked_slot! { @no_section $($rest)* }
    };
    (@named_section) => {
        ::core::compile_error!(
            "a thread-local key's section is the slot section: drop the declaration's link_section"
        );
    };
    ($(#[$($attr:tt)*])* $vis:vis static $name:ident: $t:ty = $init:expr;) => {
        $crate::__perry_linked_slot! { @no_section $(#[$($attr)*])* }
        $(#[$($attr)*])*
        #[cfg_attr(
            any(
                target_os = "linux",
                target_os = "android",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd"
            ),
            unsafe(link_section = "perry_tls_slots")
        )]
        #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_tls"))]
        $vis static $name: $t = {
            const _: () = assert!(
                ::core::mem::size_of::<$t>() == ::core::mem::size_of::<$crate::tls_hot::SlotId>()
                    && ::core::mem::align_of::<$t>()
                        == ::core::mem::align_of::<$crate::tls_hot::SlotId>(),
                "a link-section slot entry must be exactly a SlotId"
            );
            $init
        };
    };
}

/// The storage and the resolver of one declaration.
///
/// `GUARD` is 1 exactly when `$t` has drop glue, so the guard (and with it the
/// thread-local's destructor) exists exactly when a cached address could
/// otherwise outlive the value.
///
/// The `const` form hands its initialiser to `std::thread_local!` as is. The
/// expression form keeps std's storage `const` too, an empty [`LazySlot`], and
/// runs the initialiser here, in Perry code, on the first touch. std's lazy
/// storage would run it inside `get_or_init_slow`, whose unreachable-state
/// abort formats an `io::Error`: an edge every first touch of every
/// expression-form thread-local carried into the GC effects analysis.
#[doc(hidden)]
#[macro_export]
macro_rules! __perry_thread_local_resolver {
    ($name:ident, $t:ty, const $init:block) => {
        #[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
        $crate::__perry_single_thread_resolver! { $name, $t, const $init }
        #[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
        $crate::__perry_threaded_resolver! { $name, $t, const $init }
    };
    ($name:ident, $t:ty, expr ($init:expr_2021)) => {
        #[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
        $crate::__perry_single_thread_resolver! { $name, $t, expr ($init) }
        #[cfg(not(all(target_family = "wasm", not(target_feature = "atomics"))))]
        $crate::__perry_threaded_resolver! { $name, $t, expr ($init) }
    };
}

/// [`__perry_thread_local_resolver`] on a target with threads: a
/// `std::thread_local!` whose address the cache holds.
#[doc(hidden)]
#[macro_export]
macro_rules! __perry_threaded_resolver {
    ($name:ident, $t:ty, const $init:block) => {
        type Storage = $crate::tls_hot::HotCell<$t, { ::core::mem::needs_drop::<$t>() as usize }>;
        $crate::__perry_thread_local_storage!(Storage, const $init);
        impl $crate::tls_hot::HotResolve for $name {
            fn resolve(idx: u32) -> ::core::result::Result<*mut u8, $crate::tls_hot::AccessError> {
                STORAGE.try_with(|cell| {
                    // A guard ignores an uncached index at teardown; for a
                    // drop-free T this operation is empty by construction.
                    cell.arm_guard(idx);
                    cell.value_addr()
                })
            }
        }
    };
    ($name:ident, $t:ty, expr ($init:expr_2021)) => {
        #[cfg(not(target_os = "android"))]
        type Storage = $crate::tls_hot::HotCell<
            $crate::tls_hot::LazySlot<$t>,
            { ::core::mem::needs_drop::<$t>() as usize },
        >;
        #[cfg(not(target_os = "android"))]
        ::std::thread_local! {
            static STORAGE: Storage = const { <Storage>::new($crate::tls_hot::LazySlot::empty()) };
        }
        #[cfg(not(target_os = "android"))]
        impl $crate::tls_hot::HotResolve for $name {
            fn resolve(idx: u32) -> ::core::result::Result<*mut u8, $crate::tls_hot::AccessError> {
                STORAGE.try_with(|cell| {
                    let value = cell.lazy_value_addr(|| $init);
                    // A guard ignores an uncached index at teardown; for a
                    // drop-free T this operation is empty by construction.
                    cell.arm_guard(idx);
                    value
                })
            }
        }
        #[cfg(target_os = "android")]
        type Storage = $crate::tls_hot::HotCell<$t, { ::core::mem::needs_drop::<$t>() as usize }>;
        #[cfg(target_os = "android")]
        $crate::__perry_thread_local_storage!(Storage, expr ($init));
        #[cfg(target_os = "android")]
        impl $crate::tls_hot::HotResolve for $name {
            fn resolve(idx: u32) -> ::core::result::Result<*mut u8, $crate::tls_hot::AccessError> {
                STORAGE.try_with(|cell| {
                    cell.arm_guard(idx);
                    cell.value_addr()
                })
            }
        }
    };
}

/// Emit `$item` under only the `cfg` attributes of `[$attrs]`.
#[doc(hidden)]
#[macro_export]
macro_rules! __perry_thread_local_cfg {
    ([] [$($keep:tt)*] $item:item) => {
        $($keep)* $item
    };
    ([#[cfg $cond:tt] $($rest:tt)*] [$($keep:tt)*] $item:item) => {
        $crate::__perry_thread_local_cfg! { [$($rest)*] [$($keep)* #[cfg $cond]] $item }
    };
    ([#[$($other:tt)*] $($rest:tt)*] $keep:tt $item:item) => {
        $crate::__perry_thread_local_cfg! { [$($rest)*] $keep $item }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __perry_thread_local_storage {
    ($storage:ty, const $init:block) => {
        #[cfg(not(target_os = "android"))]
        ::std::thread_local! {
            static STORAGE: $storage = const { <$storage>::new($init) };
        }
        #[cfg(target_os = "android")]
        static STORAGE: $crate::tls_os_pool::LocalKey<$storage> =
            $crate::tls_os_pool::LocalKey::new(|| <$storage>::new($init));
    };
    ($storage:ty, expr ($init:expr_2021)) => {
        #[cfg(not(target_os = "android"))]
        ::std::thread_local! {
            static STORAGE: $storage = <$storage>::new($init);
        }
        #[cfg(target_os = "android")]
        static STORAGE: $crate::tls_os_pool::LocalKey<$storage> =
            $crate::tls_os_pool::LocalKey::new(|| <$storage>::new($init));
    };
}

#[cfg(test)]
mod provider_tests;

/// The claimed names from claim index `from` on, in index order (image run
/// capture and its replay check).
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
))]
pub(crate) fn claims_in_order(from: u32) -> Vec<(Vec<u8>, u32)> {
    let m = CLAIM_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut v: Vec<(Vec<u8>, u32)> = m
        .iter()
        .filter(|&(_, &i)| i >= from)
        .map(|(k, &i)| (k.clone(), i))
        .collect();
    crate::cold_sort::sort_by_key(&mut v, |e| e.1);
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn anonymous_claim_key_is_the_decimal_address() {
        for address in [0usize, 7, 10, 4096, 0x7fff_dead_beef, usize::MAX] {
            assert_eq!(
                super::anonymous_claim_key(address),
                format!("anonymous:{address}").into_bytes()
            );
        }
    }

    /// Every cached address must equal the address of the `thread_local!` it
    /// mirrors. The slots are untyped, so this is what stands between a
    /// mis-wired [`super::fill`] and a well-typed reference to the wrong
    /// object.
    #[test]
    fn cached_addresses_match_thread_locals() {
        let hot = super::hot();
        assert_eq!(hot.arena, crate::arena::arena_hot_addr(), "arena");
        assert_eq!(
            hot.inline_state,
            crate::arena::inline_state_hot_addr(),
            "inline_state"
        );
        assert_eq!(
            hot.page_generation_cache,
            crate::arena::page_generation_cache_hot_addr(),
            "page_generation_cache"
        );
        assert_eq!(
            hot.page_generations,
            crate::arena::page_generations_hot_addr(),
            "page_generations"
        );
        assert_eq!(
            hot.arena_free_list,
            crate::gc::arena_free_list_hot_addr(),
            "arena_free_list"
        );
        assert_eq!(
            hot.arena_free_list_nonempty,
            crate::gc::arena_free_list_nonempty_hot_addr(),
            "arena_free_list_nonempty"
        );
        assert_eq!(
            hot.birth_extra_flags,
            crate::gc::birth_extra_flags_hot_addr(),
            "birth_extra_flags"
        );
        assert_eq!(
            hot.incremental_mark_valid_ptrs,
            crate::gc::incremental_mark_valid_ptrs_hot_addr(),
            "incremental_mark_valid_ptrs"
        );
        assert_eq!(
            hot.incremental_mark_minor_only,
            crate::gc::incremental_mark_minor_only_hot_addr(),
            "incremental_mark_minor_only"
        );
        assert_eq!(
            hot.learned_inline_fields,
            crate::object::learned_inline_fields_hot_addr(),
            "learned_inline_fields"
        );
        assert_eq!(
            hot.temp_roots,
            crate::gc::temp_roots_hot_addr(),
            "temp_roots"
        );
        assert_eq!(
            hot.runtime_handle_stack.get(),
            crate::gc::runtime_handle_stack_hot_addr(),
            "runtime_handle_stack"
        );
        assert_eq!(
            hot.agent_ptrs.get(),
            crate::agent_ptrs::hot_addr(),
            "agent_ptrs"
        );
        assert_eq!(
            hot.agent_shape_dir,
            crate::object::shapes::agent_shape_dir_hot_addr(),
            "agent_shape_dir"
        );
        assert_eq!(
            hot.agent_commit,
            crate::object::shapes::agent_commit_hot_addr(),
            "agent_commit"
        );
        assert_eq!(
            hot.agent_layout_image,
            crate::object::class_image::agent_layout_image_hot_addr(),
            "agent_layout_image"
        );
        assert_eq!(
            hot.agent_word_dir,
            crate::object::shapes::agent_word_dir_hot_addr(),
            "agent_word_dir"
        );
        assert_eq!(
            hot.typed_array_prototypes,
            crate::object::typed_array_chain::cells::hot_addr(),
            "typed_array_prototypes"
        );
        assert_eq!(
            hot.builtin_prototype_nodes,
            crate::object::layout_probe::nodes_hot_addr(),
            "builtin_prototype_nodes"
        );
        assert_eq!(hot.pheap_heap, crate::pheap::heap_hot_addr(), "pheap_heap");
        assert_eq!(
            hot.pheap_states,
            crate::pheap::states_hot_addr(),
            "pheap_states"
        );
    }

    /// No slot may be null after `hot()` — a null would mean `fill` skipped a
    /// provider, and the typed accessor would dereference it.
    #[test]
    fn every_slot_is_populated() {
        let hot = super::hot();
        for (name, ptr) in [
            ("arena", hot.arena),
            ("inline_state", hot.inline_state),
            ("page_generation_cache", hot.page_generation_cache),
            ("page_generations", hot.page_generations),
            ("arena_free_list", hot.arena_free_list),
            ("arena_free_list_nonempty", hot.arena_free_list_nonempty),
            ("birth_extra_flags", hot.birth_extra_flags),
            (
                "incremental_mark_valid_ptrs",
                hot.incremental_mark_valid_ptrs,
            ),
            (
                "incremental_mark_minor_only",
                hot.incremental_mark_minor_only,
            ),
            ("learned_inline_fields", hot.learned_inline_fields),
            ("temp_roots", hot.temp_roots),
            ("runtime_handle_stack", hot.runtime_handle_stack.get()),
            ("agent_ptrs", hot.agent_ptrs.get()),
            ("agent_shape_dir", hot.agent_shape_dir),
            ("agent_commit", hot.agent_commit),
            ("agent_layout_image", hot.agent_layout_image),
            ("agent_word_dir", hot.agent_word_dir),
            ("typed_array_prototypes", hot.typed_array_prototypes),
            ("pheap_heap", hot.pheap_heap),
            ("pheap_states", hot.pheap_states),
        ] {
            assert!(!ptr.is_null(), "{name} slot was left null by fill()");
        }
    }

    /// Handle scopes are used while a thread is still starting. Their cold
    /// fallback must therefore remain usable without recursively filling the
    /// cache that is trying to discover the handle-stack address (#9183).
    #[test]
    fn runtime_handles_do_not_fill_an_unpublished_cache() {
        std::thread::spawn(|| {
            let slots = super::HOT.with(|cell| cell.get());
            // SAFETY: this is the current thread's const-initialized `HOT`.
            assert!(unsafe { (*slots).temp_roots.is_null() });
            assert!(super::hot_if_published().is_none());

            {
                let scope = crate::gc::RuntimeHandleScope::new();
                let handle = scope.root_nanbox_u64(0);
                assert_eq!(handle.get_nanbox_u64(), 0);
            }

            // Scope creation, push, read and drop all stayed on the fallback;
            // none was allowed to re-enter `fill`.
            assert!(unsafe { (*slots).temp_roots.is_null() });
            assert!(super::hot_if_published().is_none());
        })
        .join()
        .expect("unpublished-cache probe thread panicked");
    }

    /// The direct thread-specific-data path must be live on this platform.
    ///
    /// This is the liveness assertion for #7469's structural half. Every other
    /// test here passes identically whether `hot()` costs an `_tlv_get_addr`
    /// call or three inline instructions, so without this one a silent fallback
    /// would make the change inert and nothing would go red.
    #[cfg(all(
        target_vendor = "apple",
        target_arch = "aarch64",
        target_pointer_width = "64"
    ))]
    #[test]
    fn direct_tsd_path_is_live() {
        let expected = super::hot() as *const super::HotTls;
        assert!(
            super::darwin_tsd::active(),
            "direct TSD path fell back to _tlv_get_addr — the #7469 structural \
             fix is inert on this run"
        );
        let key = super::darwin_tsd::KEY.load(std::sync::atomic::Ordering::Relaxed);
        // SAFETY: `active()` above proves the key came from pthread_key_create.
        let direct = unsafe { super::darwin_tsd::get(key) } as *const super::HotTls;
        assert_eq!(
            direct, expected,
            "direct TSD read disagreed with the published cache address"
        );
    }

    /// The direct read must agree with `pthread_getspecific` for the same key.
    ///
    /// `get()` open-codes what libpthread does; this is the check that says so
    /// against the real implementation rather than against our own belief about
    /// it. If Apple ever moves the TSD array, this fails here rather than in
    /// the allocator.
    #[cfg(all(
        target_vendor = "apple",
        target_arch = "aarch64",
        target_pointer_width = "64"
    ))]
    #[test]
    fn direct_read_matches_pthread_getspecific() {
        let mut key: libc::pthread_key_t = 0;
        // SAFETY: `key` is a live local for the duration of the call.
        assert_eq!(unsafe { libc::pthread_key_create(&mut key, None) }, 0);
        let sentinel = 0x5eed_1234_usize as *mut libc::c_void;
        // SAFETY: `key` was just created.
        assert_eq!(
            unsafe { libc::pthread_setspecific(key, sentinel) },
            0,
            "pthread_setspecific rejected a freshly created key"
        );
        // SAFETY: as above.
        let direct = unsafe { super::darwin_tsd::get(key as usize) };
        // SAFETY: as above.
        let via_pthread = unsafe { libc::pthread_getspecific(key) };
        assert_eq!(direct as *mut libc::c_void, via_pthread);
        assert_eq!(direct, sentinel.cast());
        // SAFETY: as above.
        unsafe {
            libc::pthread_setspecific(key, std::ptr::null());
            libc::pthread_key_delete(key);
        }
    }

    /// A thread that has not published yet must see null in its slot and take
    /// the cold path, not another thread's cache.
    #[cfg(all(
        target_vendor = "apple",
        target_arch = "aarch64",
        target_pointer_width = "64"
    ))]
    #[test]
    fn a_fresh_thread_publishes_its_own_slot() {
        let mine = super::hot() as *const super::HotTls;
        let theirs = std::thread::spawn(|| {
            let addr = super::hot() as *const super::HotTls;
            let key = super::darwin_tsd::KEY.load(std::sync::atomic::Ordering::Relaxed);
            assert_ne!(key, super::darwin_tsd::NO_KEY);
            // SAFETY: `key` is live; the assert above proves it was created.
            let direct = unsafe { super::darwin_tsd::get(key) } as *const super::HotTls;
            assert_eq!(direct, addr, "worker thread published the wrong address");
            addr as usize
        })
        .join()
        .expect("probe thread panicked");
        assert_ne!(mine as usize, theirs, "two threads shared one cache");
    }

    /// The cache is per-thread: a second thread must resolve its own
    /// addresses, not inherit this one's.
    #[test]
    fn each_thread_caches_its_own_addresses() {
        let mine = super::hot().temp_roots as usize;
        let theirs = std::thread::spawn(|| super::hot().temp_roots as usize)
            .join()
            .expect("probe thread panicked");
        assert_ne!(
            mine, theirs,
            "two threads resolved the same temp-root address"
        );
    }

    // -----------------------------------------------------------------
    // Generic slots
    // -----------------------------------------------------------------

    crate::perry_thread_local! {
        static PROBE_CONST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static PROBE_EXPR: std::cell::RefCell<Vec<u64>> = std::cell::RefCell::new(Vec::new());
        static PROBE_SECOND: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    /// The address a `perry_thread_local!` hands out is this thread's real
    /// storage, and it is stable across accesses.
    ///
    /// The named slots need `cached_addresses_match_thread_locals` because a
    /// human writes the pairing; here the storage, the resolver and the key's
    /// `T` all come from one declaration, so this is a liveness check (the slot
    /// really is being used) rather than a correctness one.
    #[test]
    fn a_generic_slot_is_this_threads_storage() {
        PROBE_CONST.with(|c| c.set(0x5eed));
        let first = PROBE_CONST.with(|c| c as *const _ as usize);
        let second = PROBE_CONST.with(|c| c as *const _ as usize);
        assert_eq!(first, second, "the cached address moved between accesses");
        assert_eq!(PROBE_CONST.with(|c| c.get()), 0x5eed);

        // Liveness: the access above must actually have gone through a slot.
        // Every other assertion in this module passes identically whether the
        // cache is used or every read falls back to `_tlv_get_addr`, so without
        // this one the whole mechanism could be inert and nothing would go red.
        let idx = PROBE_CONST.slot_index();
        assert!(
            (idx as usize) < super::HOT_SLOT_CAPACITY,
            "the declaration never claimed a slot (idx {idx})",
        );
        assert_eq!(
            super::hot().slot(idx) as usize,
            first,
            "the slot does not hold the address `with` handed out",
        );
    }

    /// Distinct declarations must never share a slot: that is the one way a
    /// generic slot could hand out a correctly-typed reference to the wrong
    /// object, which is the hazard the module docs are about.
    #[test]
    fn distinct_declarations_do_not_share_a_slot() {
        PROBE_CONST.with(|c| c.set(11));
        PROBE_SECOND.with(|c| c.set(22));
        assert_eq!(PROBE_CONST.with(|c| c.get()), 11);
        assert_eq!(PROBE_SECOND.with(|c| c.get()), 22);
        let a = PROBE_CONST.with(|c| c as *const _ as usize);
        let b = PROBE_SECOND.with(|c| c as *const _ as usize);
        assert_ne!(a, b, "two declarations resolved to one address");
    }

    /// Each thread resolves its own storage, and a worker's slot must not
    /// leak into the parent's cache.
    #[test]
    fn a_generic_slot_is_per_thread() {
        PROBE_EXPR.with(|v| v.borrow_mut().push(1));
        let mine = PROBE_EXPR.with(|v| v as *const _ as usize);
        let theirs = std::thread::spawn(|| {
            PROBE_EXPR.with(|v| {
                assert!(
                    v.borrow().is_empty(),
                    "a worker inherited the parent thread's value"
                );
                v.borrow_mut().push(2);
            });
            PROBE_EXPR.with(|v| v as *const _ as usize)
        })
        .join()
        .expect("probe thread panicked");
        assert_ne!(mine, theirs, "two threads shared one slot's storage");
        assert_eq!(PROBE_EXPR.with(|v| v.borrow().clone()), vec![1]);
    }

    /// Hammer the claim path from many threads at once: a lost race that
    /// leaked an index would show up as capacity draining far past the number
    /// of declarations.
    #[test]
    fn concurrent_first_touch_claims_one_slot_per_declaration() {
        let before = super::claimed_slots();
        let workers: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    PROBE_CONST.with(|c| c.get());
                    PROBE_EXPR.with(|v| v.borrow().len());
                    PROBE_SECOND.with(|c| c.get());
                })
            })
            .collect();
        for w in workers {
            w.join().expect("probe thread panicked");
        }
        let after = super::claimed_slots();
        assert!(
            after - before <= 3,
            "8 threads first-touching 3 declarations claimed {} slots",
            after - before
        );
        assert!(
            (after as usize) < super::HOT_SLOT_CAPACITY,
            "slot capacity {} exhausted at {after} claims",
            super::HOT_SLOT_CAPACITY
        );
    }

    /// A declaration in this image's section claims its link-time ordinal, and
    /// a worker thread resolves the same index in its own cache.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_vendor = "apple"
    ))]
    #[test]
    fn a_declaration_claims_its_link_time_ordinal() {
        PROBE_CONST.with(|c| c.set(7));
        PROBE_SECOND.with(|c| c.set(8));
        let entries = super::linked::entries();
        let ordinal = |key: &super::SlotId| {
            super::linked_ordinal(key as *const super::SlotId as usize)
                .expect("the declaration is not in the link section")
        };
        let a = ordinal(&PROBE_CONST.slot);
        let b = ordinal(&PROBE_SECOND.slot);
        assert_ne!(a, b);
        assert_eq!(PROBE_CONST.slot_index() as usize, a);
        assert_eq!(PROBE_SECOND.slot_index() as usize, b);
        // A subsystem's declaration is in the section on every target too (on
        // Apple this one used to name its own section, which won over this one).
        crate::json::TO_JSON_RESOLVED_FOR.with(|c| c.get());
        let json = ordinal(&crate::json::TO_JSON_RESOLVED_FOR.slot);
        assert_eq!(
            crate::json::TO_JSON_RESOLVED_FOR.slot_index() as usize,
            json
        );
        assert!(
            entries.len() < super::HOT_SLOT_CAPACITY,
            "{} declarations",
            entries.len()
        );
        // Every declaration name is unique: two sharing one would have shared a slot.
        let mut names: Vec<&str> = entries.iter().map(|e| e.name()).collect();
        names.sort_unstable();
        let total = names.len();
        names.dedup();
        assert_eq!(names.len(), total, "two declarations share a name");
        // A worker finds the declaration at the index the parent claimed.
        let (wa, wb) = std::thread::spawn(|| {
            PROBE_CONST.with(|c| c.set(1));
            PROBE_SECOND.with(|c| c.set(2));
            (PROBE_CONST.slot_index(), PROBE_SECOND.slot_index())
        })
        .join()
        .expect("probe thread panicked");
        assert_eq!((wa as usize, wb as usize), (a, b));
        assert_eq!(
            super::hot().slot(a as u32) as usize,
            PROBE_CONST.with(|c| c as *const _ as usize)
        );
        assert_eq!(PROBE_CONST.with(|c| c.get()), 7);
    }

    /// A provider's copy of a declaration this image also declares gets this
    /// image's ordinal; one it does not declare is placed after the section's.
    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_vendor = "apple"
    ))]
    #[test]
    fn a_provider_claim_by_name_matches_the_image_or_follows_it() {
        PROBE_CONST.with(|c| c.get());
        let ordinal = PROBE_CONST.slot_index();
        let name = PROBE_CONST.slot.name().as_bytes();
        // SAFETY: a readable name; the address is that of no declaration.
        let same = unsafe { super::js_tls_hot_claim_slot(name.as_ptr(), name.len(), 0x10) };
        assert_eq!(same, ordinal);
        let other = b"tls_hot::tests::provider_only@1:1";
        // SAFETY: as above.
        let (first, again) = unsafe {
            (
                super::js_tls_hot_claim_slot(other.as_ptr(), other.len(), 0x10),
                super::js_tls_hot_claim_slot(other.as_ptr(), other.len(), 0x20),
            )
        };
        assert_eq!(first, again);
        assert!(first as usize >= super::linked::entries().len());
    }

    /// A value with a destructor must stop being served from the cache the
    /// moment its thread starts destroying it.
    ///
    /// The ordering is the point. std runs thread-local destructors in reverse
    /// registration order, so touching `AFTER_PROBE` *first* and `PROBE_EXPR`
    /// second puts `PROBE_EXPR`'s destructor ahead of `AFTER_PROBE`'s: by the
    /// time `AFTER_PROBE` drops and re-reads the key, the guard must already
    /// have un-published it. Without the guard this test reads a dropped `Vec`
    /// — the exact use-after-free the named-field cache has no defence against.
    #[test]
    fn teardown_unpublishes_a_dropping_value() {
        use std::sync::atomic::{AtomicU8, Ordering};
        static OBSERVED: AtomicU8 = AtomicU8::new(0);
        const UNSEEN: u8 = 0;
        const REPORTED_DESTROYED: u8 = 1;
        const SERVED_STALE: u8 = 2;

        struct AfterProbe;
        impl Drop for AfterProbe {
            fn drop(&mut self) {
                let state = match PROBE_EXPR.try_with(|v| v.borrow().len()) {
                    Ok(_) => SERVED_STALE,
                    Err(_) => REPORTED_DESTROYED,
                };
                OBSERVED.store(state, Ordering::SeqCst);
            }
        }
        thread_local! {
            static AFTER_PROBE: AfterProbe = const { AfterProbe };
        }

        std::thread::spawn(|| {
            // Registration order: AFTER_PROBE, then PROBE_EXPR's storage.
            AFTER_PROBE.with(|_| {});
            PROBE_EXPR.with(|v| v.borrow_mut().push(7));
        })
        .join()
        .expect("probe thread panicked");

        assert_eq!(
            OBSERVED.load(Ordering::SeqCst),
            REPORTED_DESTROYED,
            "a destroyed thread-local was still served from the hot cache \
             (0 = the probe never ran, 2 = it read the dropped value)",
        );
        assert_ne!(OBSERVED.load(Ordering::SeqCst), UNSEEN);
    }

    /// Real converted declarations, across many short-lived threads.
    ///
    /// `perry/thread`'s `spawn` and `parallelMap` run JS on OS threads with
    /// their own arenas, so every converted declaration is resolved, published
    /// and destroyed once per worker. This drives that cycle 64 times over the
    /// registry probes the profiles named — the ones `asyncpipe` and `interp`
    /// spend their `_tlv_get_addr` on — and asserts both that nothing faults
    /// and that repeated thread turnover cannot drain slots: an index is
    /// claimed per *declaration*, not per thread.
    #[test]
    fn converted_declarations_survive_thread_turnover() {
        crate::test_isolation::in_own_process(|| {
            fn touch_the_converted_registries() -> usize {
                let mut seen = 0;
                for probe in [0usize, 1, 0x1000, usize::MAX / 2] {
                    seen += usize::from(crate::map::is_registered_map(probe));
                    seen += usize::from(crate::set::is_registered_set(probe));
                    seen += usize::from(crate::buffer::is_registered_buffer(probe));
                    seen += usize::from(crate::symbol::is_registered_symbol(probe));
                    seen += usize::from(
                        crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
                            (probe as *const u8) as i64,
                        ))
                        .is_some(),
                    );
                }
                seen
            }

            touch_the_converted_registries();
            let after_main = super::claimed_slots();

            for _ in 0..8 {
                let batch: Vec<_> = (0..8)
                    .map(|_| std::thread::spawn(touch_the_converted_registries))
                    .collect();
                for worker in batch {
                    worker.join().expect("worker thread panicked");
                }
            }

            let after_workers = super::claimed_slots();
            // A TOLERANCE, not equality, and the reason is the measurement rather
            // than the mechanism: `claimed_slots()` is PROCESS-global, so any other
            // test in this binary that touches a converted declaration for the
            // first time lands a claim inside this window. Under `--test-threads=1`
            // the delta is exactly 0; in parallel it is 0 or a stray 1-2 from a
            // neighbour. Asserting equality made this fail 6/6 under load while
            // passing 3/3 in isolation and 1/1 single-threaded.
            //
            // The tolerance still separates the two outcomes by two orders of
            // magnitude: per-THREAD claiming — the bug this test exists to catch —
            // would add 5 declarations x 64 workers = 320, not 1.
            const TURNOVER_CLAIM_TOLERANCE: u32 = 8;
            let extra = after_workers.saturating_sub(after_main);
            assert!(
                extra <= TURNOVER_CLAIM_TOLERANCE,
                "64 worker threads claimed {extra} extra slots (tolerance \
                 {TURNOVER_CLAIM_TOLERANCE}); indices must be per declaration, not \
                 per thread — per-thread claiming would add 5 x 64 = 320",
            );
            assert!(
                (after_workers as usize) < super::HOT_SLOT_CAPACITY,
                "capacity {} exhausted at {after_workers}",
                super::HOT_SLOT_CAPACITY,
            );
            // And the parent thread's own cache is still serving after all that.
            assert_eq!(touch_the_converted_registries(), 0);
        });
    }

    /// The guard exists exactly when the value has something to destroy — that
    /// is what keeps drop-free declarations off std's destructor path.
    #[test]
    fn the_guard_tracks_drop_glue() {
        assert_eq!(
            std::mem::size_of::<super::HotCell<std::cell::Cell<u64>, 0>>(),
            std::mem::size_of::<std::cell::Cell<u64>>(),
            "a drop-free declaration paid for a guard",
        );
        assert!(!std::mem::needs_drop::<
            super::HotCell<std::cell::Cell<u64>, 0>,
        >());
        assert!(std::mem::needs_drop::<
            super::HotCell<std::cell::RefCell<Vec<u64>>, 1>,
        >());
    }
}
