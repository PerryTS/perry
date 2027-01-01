//! Death pruning for object-ADDRESS-keyed side tables (2026-07-09 GC audit,
//! wave 2 batch B).
//!
//! Nineteen runtime side tables are keyed by the raw address of an owning heap
//! object (descriptor tables, symbol-keyed properties and accessors, closure
//! dynamic props, arguments metadata, recorded prototypes, exotic expandos,
//! array expandos and iterator brands, the shape and transition caches,
//! synthetic class ids, console instances, boxed-primitive payloads,
//! reflect-metadata targets, `node:vm` metadata, fs FileHandle fds) — see
//! [`DEAD_KEY_PRUNES`], which is the authoritative list.
//! The owning GC types mostly have no
//! finalize hook, so nothing told those tables when the owner died: entries —
//! and any strongly-rooted values inside them (accessor closures, symbol
//! property values, expando values) — leaked forever, and a NEW object
//! allocated at the recycled address inherited the dead owner's entries (the
//! ABA hazard behind e.g. "read-only property" errors on fresh objects).
//!
//! ★ #8174 — WHY THE LIST IS A REGISTRY. For a table that is REKEYED
//! rather than re-derived (its key slot is rewritten in place by
//! `RuntimeRootVisitor::visit_metadata_*`), a missing prune is not a leak. The
//! arena recycles the dead key's address, the recycled bytes are read as a
//! `GcHeader`, and a coincidental `GC_FLAG_FORWARDED` byte makes the next
//! cycle's rewrite pass follow a garbage forwarding pointer (#8040: a `TypeError:
//! value is not a function` in an unrelated function). [`DEAD_KEY_PRUNES`] below is
//! the list `fan_out` iterates, and `scripts/check/gc_rekeyed_key_tables.py` reads it: every
//! rekey site in the tree needs a written verdict in
//! `scripts/check/baselines/gc_rekeyed_key_tables.json`, a `dead_owner:` verdict must name a
//! prune that is actually in this array, and an exemption that matches nothing
//! fails too. Adding a rekeyed table without a prune is a build failure.
//!
//! Note the ORDER on the copying minor: the rewrite pass runs BEFORE this
//! prune (`copying.rs` rewrites, then
//! `finalize_dead_copied_minor_from_space_side_allocations` prunes). A prune
//! therefore protects the NEXT cycle, which is sound only because the address
//! is not recycled until `copying_reset_from_spaces_and_flip`, strictly later
//! still.
//!
//! This module supplies the two deadness predicates and the fan-out passes,
//! mirroring the Set registry liveness policy. Map storage is owned by
//! its header and uses the ordinary type finalizer instead:
//!
//! * [`prune_dead_owner_side_tables_post_trace`] runs at sweep entry of the
//!   non-copying cycle kinds (marks fresh, nothing freed or reallocated yet)
//!   — wired into `IncrementalSweepState::with_dead_collection_finalize`.
//! * [`prune_dead_owner_side_tables_copied_minor`] runs in the copied-minor
//!   fast path right before the from-space flip — wired into
//!   `finalize_dead_copied_minor_from_space_side_allocations`.
//!
//! Deadness rules (the audit's central caveat): a MINOR trace never marks
//! old-gen/malloc'd objects, so an unmarked header only proves death for an
//! object in the young set that minor traced (the nursery, and on a copying
//! minor the blocks it promotes in place: [`died_in_this_minor`]); everything
//! else is only provably dead after a FULL trace. Both predicates additionally require the
//! owner address to be attributable to THIS thread's heap (arena page classification or the
//! thread's malloc-tracked header list) before reading any header byte —
//! several of the pruned tables are process-global and can hold other
//! threads' heap addresses (whose mark bits this thread's trace says nothing
//! about), plus Box-leaked pseudo-objects (well-known symbols) with no
//! GcHeader at all. Unattributable owners are skipped: the residual leak
//! (entries owned by a foreign thread's dead objects, and owners already
//! freed by an earlier minor malloc sweep) is documented and bounded by
//! cross-thread usage.

use super::*;
use crate::object_value_doors::object_door;

/// Post-trace deadness probe. Carries a pass-local, lazily built snapshot of
/// the thread's malloc-tracked headers: the shared
/// `gc_malloc_header_is_tracked` helper force-builds the copied-minor malloc
/// REGISTRY (`ensure_set_built`) — a state transition the fallback
/// mark-sweep path deliberately avoids
/// (`test_copied_minor_malloc_scaling_falls_back_when_registry_unavailable`)
/// — so the probe snapshots `MALLOC_STATE.objects` privately instead. The
/// snapshot is built at most once per pass, and only if some table actually
/// holds a non-arena owner address. No mutator runs between sweep entry and
/// the probes, so it cannot go stale within the pass.
struct PostTraceProbe {
    full_trace: bool,
    /// This cycle sweeps the malloc-tracked objects, so a malloc owner it
    /// leaves unmarked is freed by it (`oldgen::malloc_sweep_frees`).
    malloc_swept: bool,
    malloc_headers: RefCell<Option<crate::fast_hash::PtrHashSet<usize>>>,
}

impl PostTraceProbe {
    fn new(full_trace: bool, malloc_swept: bool) -> Self {
        Self {
            full_trace,
            malloc_swept,
            malloc_headers: RefCell::new(None),
        }
    }

    fn malloc_header_tracked(&self, header: usize) -> bool {
        let mut slot = self.malloc_headers.borrow_mut();
        let set = slot.get_or_insert_with(|| {
            MALLOC_STATE.with(|s| s.borrow().objects.iter().map(|&h| h as usize).collect())
        });
        set.contains(&header)
    }

    /// True when the side-table owner at `addr` is provably dead at
    /// post-trace time. `expected_obj_type` narrows the check for tables
    /// whose owners are always one GC type (closures, symbols); `None`
    /// accepts any registered GC type. Address reuse note: if the owner died
    /// and its address was already recycled by a LIVE object, this returns
    /// `false` and the (stale) entry survives — same contract as the Map
    /// registry pass; the entry is dropped the first time a post-trace pass
    /// observes the address dead.
    fn owner_is_dead(&self, addr: usize, expected_obj_type: Option<u8>) -> bool {
        let Some((header, in_arena)) = self.attributed_owner_header(addr) else {
            return false;
        };
        if !owner_type_matches(header, expected_obj_type) {
            return false;
        }
        let flags = unsafe { crate::gc::mark_state::flags(header) };
        // A full's page pass frees every page-heap cell
        // the trace did not mark, a growth stub included (the trace marks a
        // stub something still names). So in a full trace an unmarked stub IS
        // dead here, and the records keyed by its address (its element-shape
        // record) go in this prune: the pass never visits a dead cell that
        // has no finalize hook.
        // The same in a young collection: an unmarked
        // young stub is freed by its page pass (an old parent that names it
        // is on the remembered list, which marks it).
        let kept = if in_arena {
            GC_FLAG_MARKED | GC_FLAG_PINNED
        } else {
            GC_FLAG_MARKED | GC_FLAG_PINNED | GC_FLAG_FORWARDED
        };
        if flags & kept != 0 {
            return false;
        }
        if self.full_trace {
            return true;
        }
        // Minor trace: unmarked is only meaningful for objects physically in
        // the nursery (minors never mark old-gen). A malloc owner is judged by
        // the malloc sweep's own rule when this minor sweeps malloc: the
        // sweep frees it, and after that its address cannot be attributed
        // (see `attributed_owner_header`), so this is the last chance.
        // TENURED can be set before an object has physically left the
        // nursery, so the generation classification is authoritative.
        if !in_arena {
            return self.malloc_swept && unsafe { super::oldgen::malloc_sweep_frees(header) };
        }
        matches!(
            crate::arena::classify_heap_generation(addr),
            crate::arena::HeapGeneration::Nursery
        )
    }

    fn attributed_owner_header(&self, addr: usize) -> Option<(&'static GcHeader, bool)> {
        if addr < GC_HEADER_SIZE {
            return None;
        }
        let in_arena = !matches!(
            crate::arena::classify_heap_generation(addr),
            crate::arena::HeapGeneration::Unknown
        );
        if in_arena {
            // Only an allocated cell start has a header.
            if !crate::pheap::is_cell_start(addr - GC_HEADER_SIZE) {
                return None;
            }
            return unsafe {
                crate::value::addr_class::try_read_gc_header(addr).map(|h| (h, true))
            };
        }
        if !crate::value::addr_class::is_plausible_heap_addr(addr) {
            return None;
        }
        let header = addr - GC_HEADER_SIZE;
        if !self.malloc_header_tracked(header) {
            return None;
        }
        Some((unsafe { &*(header as *const GcHeader) }, false))
    }
}

#[inline]
fn owner_type_matches(header: &GcHeader, expected_obj_type: Option<u8>) -> bool {
    match expected_obj_type {
        Some(t) => header.obj_type == t,
        // Reject invalidated (obj_type = 0) and garbage headers: not provably
        // the owner any more, so skip rather than prune.
        None => gc_type_info(header.obj_type).is_some(),
    }
}

/// The shape tables' part of a full trace, before any side table is pruned.
pub(crate) fn settle_shapes_after_full_trace(synchronous_full_trace: bool) {
    // Rebuild every restamping table's ownership before consulting the
    // complete receiver census. An evicted cache entry releases its id in
    // this same post-trace window.
    crate::object::shape_carriers::recompute_after_full_trace(synchronous_full_trace);
    if synchronous_full_trace {
        crate::object::shapes::prune_uncarried_shape_descriptors_after_full_trace();
    }
    // #8112: a full trace enumerated every live object, so the old-carrier
    // notes it accumulated are exactly the shapes old objects still carry.
    // Adopting them here is what lets the gate SHED a shape — minors only
    // ever add notes, so without this the table's root set would grow
    // monotonically and no keys array would ever be reclaimed again.
    // #9726: this also clears the all-generation carried note after the
    // synchronous prune consumed it. Budgeted traces only clear the note.
    crate::object::shapes::rotate_old_carrier_epoch_after_full_trace();
}

/// Post-trace fan-out (full mark-sweep + fallback minor). Runs at sweep
/// entry, before any header is finalized or freed, so deadness probes read
/// intact headers.
pub(super) fn prune_dead_owner_side_tables_post_trace(
    full_trace: bool,
    synchronous_full_trace: bool,
    malloc_swept: bool,
) {
    debug_assert!(!synchronous_full_trace || full_trace);
    if full_trace && let Some(settle) = object_door!(SETTLE_SHAPES, settle_shapes_after_full_trace)
    {
        settle(synchronous_full_trace);
    }
    let probe = PostTraceProbe::new(full_trace, malloc_swept);
    // The atom table names no young string (atoms are minted old), so only a
    // full trace can find one of its entries dead. The end of a marking cycle
    // leaves that to the sweep (`pheap::sweep::names`).
    if full_trace && !crate::pheap::sweep::judging() {
        crate::string::prune_property_atoms(&|addr| {
            probe.owner_is_dead(addr, Some(GC_TYPE_STRING))
        });
    }
    // #9754: a minor can only find a physically young owner dead
    // (`owner_is_dead` refuses old-generation owners on a minor), so the
    // young-logged tables prune from their logs instead of walking.
    fan_out(
        &|addr| probe.owner_is_dead(addr, None),
        /* young_only = */ !full_trace,
        malloc_swept,
        None,
    );
    // #6182: drop dead weak-target HOLDERS (WeakRef / FinalizationRegistry /
    // WeakMap-WeakSet entry — all GC_TYPE_OBJECT) from the registry so the
    // copied-minor weak-processing latch (`weak_target_holders_allocated` =
    // registry non-empty) returns to zero once a transient WeakMap and its
    // entries die. The copied-minor fast path prunes inside
    // `process_weak_targets_from_registry`; this covers the full/fallback
    // (non-copying) cycles, which don't run that pass.
    if let Some(prune) = object_door!(PRUNE_WEAK_HOLDERS, crate::weakref::prune_dead_weak_holders) {
        prune(&|addr| probe.owner_is_dead(addr, Some(GC_TYPE_OBJECT)));
    }
    if synchronous_full_trace {
        crate::pheap::cmark::check_rows_after_prune();
    }
}

/// Owner domain recorded by the remaining address-keyed prune inventory.
/// Function-class metadata and its closure-specific predicate are gone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DeadKeyOwner {
    /// Any registered GC type.
    Any,
    /// `gc_malloc` cells only, which die in a malloc sweep and nowhere else.
    /// A collection without one skips the table.
    Malloc,
}

/// One address-keyed side table whose dead keys this pass drops.
#[derive(Clone, Copy)]
pub(super) struct DeadKeyPrune {
    /// The declaration this prunes, as `scripts/check/gc_rekeyed_key_tables.py`
    /// names it. Several prunes cover more than one table; the label lists
    /// them so the registry reads as an inventory rather than a call list.
    /// Read by that script and by `gc::tests::dead_owner_side_tables`, neither
    /// of which is a compilation unit the dead-code pass can see.
    pub(super) table: &'static str,
    pub(super) owner: DeadKeyOwner,
    pub(super) prune: DeadKeyPruneFn,
    /// #9754: the same prune restricted to the table's young-entry log
    /// (`gc/young_log.rs`). A MINOR can only find a young owner dead, and a
    /// young owner is always in the log, so on a minor's fan-out this visits
    /// the candidates instead of the whole table. `None` keeps the full walk
    /// on EVERY cycle, including minors; it does not defer pruning to a full
    /// collection. Both paths receive the current cycle's deadness predicate.
    pub(super) young_prune: Option<DeadKeyPruneFn>,
    /// The table holds only old, stationary metadata. Minors cannot prove it dead.
    pub(super) full_only: bool,
}

/// A prune: drops every entry whose owner the predicate reports dead.
pub(super) type DeadKeyPruneFn = fn(&dyn Fn(usize) -> bool);

/// THE REGISTRY (#8174).
///
/// `fan_out` iterates this instead of naming a dozen prunes inline, and
/// `scripts/check/gc_rekeyed_key_tables.py` reads it: a `dead_owner:<fn>` verdict in
/// `scripts/check/baselines/gc_rekeyed_key_tables.json` must name a prune that is in here, so
/// deleting an entry fails the gate rather than silently reopening #8040.
///
/// A table that is REKEYED (`RuntimeRootVisitor::visit_metadata_*` rewrites its
/// key without marking it) and is NOT in here has no death story, and a dead
/// key on such a table is not merely a leak — see `rewrite_raw_addr`'s #8174
/// note. The gate's job is to make that a build failure the day the table is
/// added, instead of a `TypeError: value is not a function` days later.
///
/// The converse is deliberately NOT required: three of these prune tables that
/// are re-keyed by a per-object move hook (`gc_type_after_payload_move`) rather
/// than by a metadata visitor, so they have no `visit_metadata_*` site at all.
pub(super) const DEAD_KEY_PRUNES: &[DeadKeyPrune] = &[
    // Re-keyed by the per-object move hook, not by a metadata visitor.
    DeadKeyPrune {
        table: "ELEMENT_SHAPES",
        owner: DeadKeyOwner::Any,
        prune: crate::array::prune_dead_element_shape_owners,
        full_only: false,
        young_prune: None,
    },
    // Lane 3: the inherited-read cache is re-keyed by a metadata visitor, so
    // it needs a death story of its own -- otherwise a recycled holder address
    // becomes a false hit that reads a live object's slot for the wrong key
    // (rewrite_raw_addr's #8174 note).
    // #6759 C1: shape records are keyed on keys_array addresses; drop the
    // ones whose keys_array died (memory only — per-hit validation covers
    // correctness for anything this misses).
    DeadKeyPrune {
        table: "state().shapes.inner (descriptors + indices)",
        owner: DeadKeyOwner::Any,
        prune: crate::object::shapes::prune_dead_shape_keys,
        full_only: false,
        young_prune: Some(crate::object::shapes::prune_dead_shape_keys_young),
    },
    // A prototype identity's word is traced through its carriers; a word whose
    // prototype died has none left, so it is cleared.
    DeadKeyPrune {
        table: "state().shapes prototype words + identity index",
        owner: DeadKeyOwner::Any,
        prune: crate::object::shapes::prune_dead_shape_prototypes,
        // A minor roots every young word (`scan_shape_table_rekey_mut`),
        // so only a full trace can find a word's prototype dead.
        full_only: true,
        young_prune: None,
    },
    // #10868 step 2.5 stage 1b: the canonical keys trie holds its arrays
    // WEAKLY, so a node whose array did not survive has to be reaped here or
    // the next probe dereferences freed memory. Runs after the shape prune
    // for the same reason the transition-cache prune does: by then a dead
    // keys edge has no descriptor left to confuse the question.
    DeadKeyPrune {
        table: "CANONICAL_KEYS (canonical keys trie)",
        owner: DeadKeyOwner::Any,
        prune: crate::object::canonical_keys::prune_dead_canonical_keys,
        full_only: true,
        young_prune: None,
    },
    // #10868 step 2.5: the same weak discipline for the class keys-array
    // memo. A dropped entry costs one rebuild, never a wrong answer.
    DeadKeyPrune {
        table: "state().object_hot.class_keys_by_id (class -> keys array memo)",
        owner: DeadKeyOwner::Any,
        prune: crate::object::alloc::prune_dead_class_keys_entries,
        full_only: true,
        young_prune: None,
    },
    DeadKeyPrune {
        table: "UTF16_INDEX_CACHE",
        owner: DeadKeyOwner::Any,
        prune: crate::string::prune_dead_utf16_indexes,
        full_only: false,
        young_prune: None,
    },
    // #8190/#8191/#8192/#8194: four more REKEYED tables that the #8174 audit
    // found had no death story at all. Each is the #8040 shape — see this
    // module's doc — and each entry is what
    // `scripts/check/baselines/gc_rekeyed_key_tables.json` now points its verdict at.
    DeadKeyPrune {
        table: "TRANSITION_CACHE_GLOBAL",
        owner: DeadKeyOwner::Any,
        prune: crate::object::prune_dead_transition_cache_entries,
        full_only: false,
        young_prune: Some(crate::object::prune_dead_transition_cache_entries_young),
    },
    // A Node-API reference at count 0 holds its object weakly in its own
    // record; a dead target is cleared to undefined (napi_get_reference_value
    // then answers NULL, as in node).
    DeadKeyPrune {
        table: "NODE_API_WEAK_REFERENCES",
        owner: DeadKeyOwner::Any,
        prune: crate::feature_hooks::prune_dead_node_api_weak_references,
        full_only: false,
        young_prune: None,
    },
    // The handle of each native object regular code holds, weakly, so that one
    // object has one handle.
    DeadKeyPrune {
        table: "HANDLES (native object -> handle)",
        owner: DeadKeyOwner::Malloc,
        prune: crate::native_object::prune_dead_handles,
        full_only: false,
        young_prune: None,
    },
    DeadKeyPrune {
        table: "SERIALIZERS / DESERIALIZERS (owning instance, v8.Serializer refs)",
        owner: DeadKeyOwner::Any,
        prune: crate::child_process::prune_dead_v8_instances,
        full_only: false,
        young_prune: None,
    },
    DeadKeyPrune {
        table: "LAST_FIRE_BY_CLOSURE (onFrame closure -> last fire time)",
        owner: DeadKeyOwner::Any,
        prune: crate::frame::prune_dead_frame_closures,
        full_only: false,
        young_prune: None,
    },
];

/// The tables a program without objects fills, for `object_support`. A copy of
/// each entry: a reference would keep the whole registry linked.
#[cfg(target_family = "wasm")]
pub(super) static CORE_DEAD_KEY_PRUNES: [DeadKeyPrune; 2] = [
    core_prune(b"ELEMENT_SHAPES"),
    core_prune(b"UTF16_INDEX_CACHE"),
];

#[cfg(target_family = "wasm")]
const fn core_prune(table: &[u8]) -> DeadKeyPrune {
    let mut index = 0;
    while !super::runtime_root_table::same_name(DEAD_KEY_PRUNES[index].table.as_bytes(), table) {
        index += 1;
    }
    DEAD_KEY_PRUNES[index]
}

fn fan_out(
    is_dead_owner: &dyn Fn(usize) -> bool,
    young_only: bool,
    malloc_swept: bool,
    mut diag: Option<&mut String>,
) {
    // Interned key pointers cached in the store-plan cache may die in this
    // collection — flush every cached verdict. Pointer identity only: the
    // entries pruned below all belong to objects that are DEAD, so no live
    // object's property lookup changes its answer. See
    // `prop_plan_gc_epoch_bump`.
    crate::object::prop_plan::prop_plan_gc_epoch_bump();
    // Weak collection indexes contain untraced owner/key addresses. Discard
    // them before a copied-minor flip or full/fallback sweep can reuse memory.
    // This is cache cleanup only: no heap walk and no weak-holder latch.
    #[cfg(target_family = "wasm")]
    let prunes = super::object_support::dead_key_prunes();
    #[cfg(not(target_family = "wasm"))]
    let prunes = DEAD_KEY_PRUNES;
    for entry in prunes {
        if young_only && entry.full_only {
            continue;
        }
        let is_dead: &dyn Fn(usize) -> bool = match entry.owner {
            DeadKeyOwner::Malloc if !malloc_swept => continue,
            DeadKeyOwner::Any | DeadKeyOwner::Malloc => is_dead_owner,
        };
        let start = diag.as_ref().map(|_| std::time::Instant::now());
        match entry.young_prune {
            Some(young_prune) if young_only => young_prune(is_dead),
            _ => (entry.prune)(is_dead),
        }
        if let (Some(detail), Some(start)) = (diag.as_deref_mut(), start) {
            use std::fmt::Write;
            write!(detail, " {:?}:{}", entry.table, start.elapsed().as_micros())
                .expect("writing dead-owner diagnostics to a String cannot fail");
        }
    }
}

/// Every address the prunes ask about, each answered with "alive", for
/// `pheap::audit::held`.
#[cfg(feature = "pheap-audit")]
pub(crate) fn audit_ask_prunes(asked: &mut dyn FnMut(usize)) {
    let asked = RefCell::new(asked);
    let ask = |addr: usize| {
        (asked.borrow_mut())(addr);
        false
    };
    crate::string::prune_property_atoms(&ask);
    fan_out(&ask, false, true, None);
    crate::weakref::prune_dead_weak_holders(&ask);
}

/// Host-owned post-trace cleanup uses the same inventory and ordering as the
/// standalone collector, but only exact host Dead answers prove owner death.
/// Native Vec/HashMap scratch uses the Rust allocator; these prunes must never
/// allocate a managed payload or call authored code. The external allocation
/// chokepoints reject managed allocation throughout this phase.
#[cfg(feature = "external-gc")]
pub(super) unsafe fn prune_dead_owner_side_tables_host_post_trace(
    context: *mut std::ffi::c_void,
    query: super::external::LivenessQuery,
) {
    let dead = |addr: usize, kind: Option<u8>| host_owner_is_dead(context, query, addr, kind);
    crate::object::shape_carriers::recompute_after_full_trace(true);
    crate::object::shapes::prune_uncarried_shape_descriptors_after_full_trace();
    crate::object::shapes::rotate_old_carrier_epoch_after_full_trace();
    crate::string::prune_property_atoms(&|addr| dead(addr, Some(GC_TYPE_STRING)));
    fan_out(&|addr| dead(addr, None), false, true, None);
    crate::weakref::prune_dead_weak_holders(&|addr| dead(addr, Some(GC_TYPE_OBJECT)));
}

#[cfg(feature = "external-gc")]
pub(super) unsafe fn host_owner_is_dead(
    context: *mut std::ffi::c_void,
    query: super::external::LivenessQuery,
    addr: usize,
    expected_kind: Option<u8>,
) -> bool {
    if addr < GC_HEADER_SIZE || query(context, addr) != 2 {
        return false;
    }
    // Query proves exact ownership and mapping before reading any header.
    owner_type_matches(&*header_from_user_ptr(addr as *const u8), expected_kind)
}
