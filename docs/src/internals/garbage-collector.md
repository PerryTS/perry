# Garbage collector: current architecture and operations

> **Reviewed against the code on 2026-11-01.** Historical plans record earlier designs. Source paths, `gc-fact` constants and `gc-symbol` checks below bind the operational description to the implementation.

Perry uses a per-thread, tracing generational collector. JavaScript values are
NaN-boxed, allocations carry an 8-byte `GcHeader`, and each runtime thread owns
a nursery plus an old-generation arena. The implementation is the
`crates/perry-runtime/src/gc/` and `crates/perry-runtime/src/arena/` module
trees; code generation's root lowering lives in
`crates/perry-codegen/src/codegen/` and `native_root_coverage/`.

## Collection paths

New GC-managed allocations normally enter nursery blocks of one aligned
region (2 MiB on Linux, 1 MiB elsewhere)
<!-- gc-fact: ALIGN = 2 * 1024 * 1024 in crates/perry-runtime/src/arena/region.rs -->.
A collection can take one of three paths:

1. **Copying minor.** At a precise safepoint, live young objects are copied,
   roots and heap slots are rewritten, and whole from-space blocks are reset.
   Survivors that have aged out are promoted into `OLD_ARENA`. This is the fast
   nursery path, and it has a whole-block variant described below.
2. **Non-moving minor/fallback.** When collection begins somewhere that cannot
   safely relocate every live reference, the nursery is marked and swept in
   place. Budgeted low-pause cycles also use a non-moving path. This is the path
   the flat `HAS_SURVIVED` → `TENURED` flag pair ages objects on.
3. **Full mark-sweep.** Major pacing, critical host pressure, explicit full
   work, or `PERRY_GEN_GC=0` trace both generations and reclaim dead old objects
   as well as nursery garbage.

**Block-granular reclamation in the full sweep.** A synchronous full sweep
reclaims an arena block without entering it when the cycle's exact pointer
census shows that the trace reached no object in the block and that no object
in it owes per-object sweep work — no finalizer, no pinned, forwarded or
already-marked header, and no address-keyed side-table entry that the full
trace's dead-owner prune does not already drop. The block cleanup then resets
or releases the block exactly as it would after walking it. Budgeted fulls,
minors, the recent general-block window and the longlived arena keep the
per-object walk. `PERRY_GC_DIAG=1` reports the reclaimed blocks, objects and
bytes on each sweep's `[gc] blocks:` line.
<!-- gc-symbol: a_dead_block_of_plain_objects_is_reclaimed_without_visiting_it in crates/perry-runtime/src/gc/tests/block_skip.rs -->
<!-- gc-symbol: a_live_neighbour_keeps_its_block_on_the_per_object_path in crates/perry-runtime/src/gc/tests/block_skip.rs -->

**The allocation-point trigger check.** `gc_check_trigger` runs on every
`gc_malloc` and every arena block fill, and nearly always finds nothing due. An
evaluation of its ladder (old-gen reclaim, whole arena, young scavenge cap,
malloc count) that finds nothing due publishes a watermark: the malloc-count
threshold, and the young cap re-expressed as a bound on the inline allocator's
current-block offset — the only two ladder quantities that move without a
runtime write. Until one is crossed, the next check is two loads and two
compares instead of the ladder. Every other input is a `TriggerInput` cell
whose writes retire the watermark, and heap-generation advances and Eden block
switches retire it too, so a skipped check is one that would have returned
without acting. Unit-test builds re-derive every fast-path answer with the full
ladder and fail on a mismatch (`crates/perry-runtime/src/gc/trigger_watermark.rs`).
<!-- gc-symbol: repeated_gc_malloc_is_answered_by_the_fast_path in crates/perry-runtime/src/gc/tests/trigger_watermark.rs -->
<!-- gc-symbol: a_watermark_the_ladder_disagrees_with_trips_the_verifier in crates/perry-runtime/src/gc/tests/trigger_watermark.rs -->

**Batching young-leaf pressure.** Dedicated young pointer-free leaves can be
collected without moving small cells, but deciding their liveness requires a
census of young small cells. A leaf service is due only when Eden plus young
leaves reaches the existing Eden allocation window and leaves occupy at least
one quarter of that window. This prevents a nearly full Eden from buying a
whole census for each small leaf birth. The small-cell copying cap remains
independent: reaching it requires a tracing minor, even below the leaf floor.
Suppressed allocation checks remain owed and run at the outermost scope exit.

For small occupancy below cap `C`, survivor occupancy `S`, and Eden window `W`,
a quiet young trigger bounds total young occupancy below
`max(S + W, C + ceil(W / 4))`, before the existing allocation and safepoint
slack. The first term is the survivor-credit policy's bound; the second bounds
the additional batching allowance. Since `S <= small < C` and `W <= C`, quiet
occupancy is below `2 * C`. The due answer and the inline allocation residual
bound come from the same predicate; a leaf birth invalidates that bound.
<!-- gc-symbol: near_full_eden_coalesces_repeated_leaf_censuses_from_owed_checks in crates/perry-runtime/src/gc/tests/leaf_census_coalescing.rs -->
<!-- gc-symbol: coalescing_cannot_grow_small_or_leaf_occupancy_past_the_bound in crates/perry-runtime/src/gc/tests/leaf_census_coalescing.rs -->

**Per-live-object cost of a synchronous full.** Three parts of a full scale
with the live set, and each has a cheaper exact form:

- *Membership.* The census answers "is this address an arena object start?"
  from one object-start bitmap per censused block (one bit per 8-byte
  alignment unit, allocated in 8 KiB chunks; oversized blocks keep a sorted
  start list). A traced pointer field costs a search over the block fences and
  one bit test.
- *Remembered-set rebuild.* Full mark drains record live old parents' strong
  old→young and old→malloc slots through the same descriptor visit that marks
  their children. The cycle buffers these entries until the remembered-set
  clear, including entries from final remark and the sweep-entry seed drain.
  The pre-clear dirty snapshot repair still covers later stores into parents
  already traced. No second old-generation walk is needed.
<!-- gc-symbol: a_full_mark_remembers_an_unbarriered_young_edge in crates/perry-runtime/src/gc/tests/full_mark_remembered.rs -->
<!-- gc-symbol: dropping_one_folded_entry_fails_young_edge_coverage in crates/perry-runtime/src/gc/tests/full_mark_remembered.rs -->

- *Sweep page accounting.* Consecutive single-page old objects are summed and
  applied to their page's metadata once, before any page-index flush that
  could zero it.
<!-- gc-symbol: start_bitmap_membership_and_floors_match_an_independent_arena_walk in crates/perry-runtime/src/gc/tests/start_bitmap.rs -->
<!-- gc-symbol: full_sweep_page_accounting_matches_the_planted_liveness in crates/perry-runtime/src/gc/tests/sweep_page_tally.rs -->

**The post-minor coverage restore is bounded by the dirty pages.** After a
minor clears the remembered set it re-derives it from the pre-clear dirty
snapshot. An owner the dirty scan visited completely is skipped; any other old
parent is walked, and of its in-body slots only those on a page the snapshot
names: an old parent's in-body slot is described by its page, so one on a
clean page owes nothing. A Map store, Set store or array that spans many pages
therefore costs a minor its dirty pages, not its size. Slots outside the
parent's body and malloc parents are owner qualified and keep the whole-owner
walk. `PERRY_GC_RESTORE_DIRTY_PAGES=0` selects the whole-owner walk for every
parent, and `=verify` runs both and aborts if the whole-owner walk finds an
entry the bounded one did not restore (test and debug builds always do).
<!-- gc-symbol: the_bounded_restore_rebuilds_the_pages_the_whole_owner_restore_rebuilds in crates/perry-runtime/src/gc/tests/restore_walk.rs -->
<!-- gc-symbol: the_witness_reports_an_unbarriered_edge in crates/perry-runtime/src/gc/tests/restore_walk.rs -->

**Promoted-cohort fulls.** Old-reclaim pacing credits every promotion to its
growth baseline, so old-gen garbage that a minor promoted and that died after
it is invisible to it. A document parse loop is that shape: each result's
top-level array is born old, its young contents stay reachable through that
array's remembered slots until a full proves the array dead, and every
nursery minor promotes the previous (dead) tree together with the current
one. A full therefore also becomes due when the bytes promoted since the last
full reach the larger of one base nursery and the old-gen live set the last
full verified. The bound is consulted only right after a nursery minor at a
precise safepoint, so the full runs with precise roots and, after an in-place
promotion, with an empty young generation; it is not an arm of the old-reclaim
growth predicate. A cohort full that reclaims less than half its cohort
doubles the bound (at most three times) and a productive one restores it, so a
heap whose promoted data stays live pays a logarithmic number of such fulls.
When the minor's promotion can reach the bound, its promotion walk records
each promoted block's census facts, and the full started at the same
safepoint adopts them instead of walking those blocks again. `PERRY_GC_DIAG=1`
prints `promoted_since_full=`/`cohort_bound=` on `[gc-trigger]` lines and a
`[gc-promoted-cohort]` line per cohort full.
<!-- gc-symbol: a_cohort_full_after_a_promotion_reclaims_the_promoted_object_that_died in crates/perry-runtime/src/gc/tests/promoted_cohort.rs -->
<!-- gc-symbol: a_retaining_promotion_schedule_pays_a_bounded_number_of_futile_cohort_fulls in crates/perry-runtime/src/gc/tests/promoted_cohort.rs -->
<!-- gc-symbol: a_cohort_full_adopts_the_promotion_census_and_collects_exactly in crates/perry-runtime/src/gc/tests/adopt_census.rs -->

**One pass per block in a synchronous full.** An unbudgeted census and an
unbudgeted sweep parse each arena block themselves instead of calling the
object cursor once per object, with the block's constants hoisted; both are
compared with the per-object walk in tests. The hole-list rebuild skips a live
old block the census proved free of invalidated headers. A full no longer
expands promoted page runs up front: a page's run is expanded only right before
the sweep invalidates a dead header on it. The mark reads its proxy and
weak-holder facts once per object, finds a pointer's census block through a
direct-mapped 1 MiB window index, and marks a pointer-free object that is not a
forwarding stub without queueing it.
<!-- gc-symbol: the_whole_block_census_records_exactly_what_the_per_object_census_records in crates/perry-runtime/src/gc/tests/census_whole_block.rs -->
<!-- gc-symbol: the_whole_block_sweep_matches_the_per_object_sweep in crates/perry-runtime/src/gc/tests/sweep_whole_block.rs -->
<!-- gc-symbol: a_hole_in_a_live_block_reaches_the_free_list_and_hole_free_blocks_are_not_parsed in crates/perry-runtime/src/gc/tests/sweep_hole_rebuild.rs -->
<!-- gc-symbol: a_dead_object_on_a_described_page_leaves_the_page_accounting_exact in crates/perry-runtime/src/gc/tests/sweep_described_runs.rs -->
<!-- gc-symbol: the_block_window_index_answers_exactly_like_the_fence_search in crates/perry-runtime/src/gc/tests/census_block_windows.rs -->
<!-- gc-symbol: unqueued_leaf_marks_keep_leaves_and_a_forwarded_leaf_still_hops in crates/perry-runtime/src/gc/tests/leaf_marks.rs -->
<!-- gc-symbol: a_full_skips_a_weak_holders_weak_slot_through_the_per_object_fact in crates/perry-runtime/src/gc/tests/mark_slot_hoists.rs -->

`PERRY_GC_SCAVENGE` is on by default and lets nursery pressure route to the
direct minor. `PERRY_GC_SCAVENGE_NURSERY_MB` tunes its base high-water cap,
16 MiB by default
<!-- gc-fact: SCAVENGE_NURSERY_CAP_DEFAULT_MB = 16 in crates/perry-runtime/src/gc/policy/nursery_cap.rs -->.
The effective cap is a survival-driven ladder over that base, counted in
quarters of it
<!-- gc-fact: NURSERY_CAP_SCALE_UNIT = 4 in crates/perry-runtime/src/gc/tenuring.rs -->:
each thread starts at a quarter of the base
<!-- gc-fact: NURSERY_CAP_SCALE_MIN = 1 in crates/perry-runtime/src/gc/tenuring.rs -->
(4 MiB) and stays there while its minors find little alive, which keeps the
young generation's footprint small. While survivor influx stays above 4% of
the cap the ladder grows in debounced ×2 steps, up to 4× the base
<!-- gc-fact: NURSERY_CAP_SCALE_MAX = 16 in crates/perry-runtime/src/gc/tenuring.rs -->
(64 MiB), and it shrinks back while influx stays below 1%. On survivor-heavy
and live-set-bound workloads copying survivors, not a minor's fixed cost,
dominates, and a bigger Eden gives them time to die. The survivor target, the
promoted-cohort floor and the allocation-census seed point stay keyed on the
base: they measure lifetimes in bytes allocated, which a smaller Eden must not
shorten. Generated write barriers are also on
by default. Turning them off makes generational minors unsound, so the runtime
deliberately falls back to full mark-sweep.

Old-generation page defragmentation is implemented, including the mutable-root
rewrite contract that relocating an old page requires, but it is **opt-in**:
`select_old_page_defrag_pages` returns an empty selection unless
`PERRY_GC_OLD_DEFRAG=1`. It shipped on by default once and was reverted, because
no fragmentation workload in the corpus exercises it — turning it back on is
gated on a stress corpus existing, not on the contract. Nursery evacuation and
normal old-generation sweep are unaffected either way.

## Aging, promotion, and where an object is born {#aging-promotion-and-where-an-object-is-born}

The copying minor's tenuring threshold is **adaptive, not fixed**: it is the
largest number of survivals `S` whose projected survivor occupancy still fits
the desired survivor size, held between the occupancy floor of 2
<!-- gc-fact: OCCUPANCY_MIN_SURVIVALS = 2 in crates/perry-runtime/src/gc/tenuring.rs -->
and the occupancy ceiling of 3
<!-- gc-fact: OCCUPANCY_MAX_SURVIVALS = 3 in crates/perry-runtime/src/gc/tenuring.rs -->,
and it drops to 1 (promote on first copy) when a measured survival-rate lock
shows the aging round is filtering nothing. The ceiling bounds the occupancy
rule only, not the lock: a small survivor influx no longer raises `S` to 4, which
re-copied every survivor once more for no measured benefit.
`PERRY_GC_TENURING_SURVIVALS_MAX=4` restores the previous climb to the header's
limit of 4
<!-- gc-fact: GC_COPY_PROMOTION_SURVIVALS = 4 in crates/perry-runtime/src/gc/layout.rs -->;
`PERRY_GC_TENURING_SURVIVALS=<n>` pins `S` for every minor and overrides both.
The loop is always on; `crates/perry-runtime/src/gc/tenuring.rs` is its
definition and states the feedback signal it uses.

While the first nursery-growth sample is awaiting its first survivor round,
copying minors keep pointer-bearing parents young for one additional round.
Otherwise a parent can become old before its sample reaches the controller,
then keep fresh children alive through a remembered edge after the parent dies.
The collection snapshots this policy once and reads the GC type's pointer-free
fact; leaf objects retain the ordinary age. Explicit diagnostic age pins also
retain their exact age. The existing `PERRY_GC_DIAG` stream reports
`parent_probe=` on copying minors and `[gc-nursery-policy]` feedback decisions.
Quiet unlock hysteresis advances only after fresh allocation covers the entry
Eden budget: the nursery cap minus carried survivor occupancy, credited only
up to the existing survivor target (and at most half the cap). Normal carried
survivors do not stall the clock; excessive carryover cannot make a retaining
workload leave its measured promotion lock early.

**Whole-block in-place promotion.** When the previous cycle measured a
young-survival ratio at or above 95%
<!-- gc-fact: PROMOTE_SURVIVAL_THRESHOLD_PERMILLE = 950 in crates/perry-runtime/src/gc/promote_in_place.rs -->,
the next copying minor relabels the young blocks as old-gen instead of
evacuating them object by object: nothing moves, so nothing in the heap or in
any address-keyed side table is rewritten. A promoting cycle still traces — that
is what keeps the next cycle's decision measured rather than assumed — except in
the fully-live regime at or above 98%
<!-- gc-fact: UNTRACED_PROMOTION_SURVIVAL_PERMILLE = 980 in crates/perry-runtime/src/gc/promote_in_place.rs -->,
where the trace itself is skipped and every object on the block is registered as
live. Two budgets bound the retained garbage that costs: a running cap on
promoted dead bytes
<!-- gc-fact: PROMOTED_DEAD_BUDGET_BYTES = 32 * 1024 * 1024 in crates/perry-runtime/src/gc/promote_in_place.rs -->
and an untraced-promotion floor
<!-- gc-fact: UNTRACED_PROMOTION_FLOOR_BYTES = 128 * 1024 * 1024 in crates/perry-runtime/src/gc/promote_in_place.rs -->
that forces a measuring cycle before the assumption can run away. A full
collection resets both. `PERRY_GC_PROMOTE_IN_PLACE=0` reverts to
object-by-object evacuation, and the knobs that exist to make objects *move*
(`PERRY_GC_FORCE_EVACUATE`, a resolved `PERRY_GC_SCHEDULE_SEED`) turn the path
off outright rather than silently stop exercising their own subject.
<!-- gc-symbol: in_place_promotion_leaves_the_object_at_its_address_in_old_gen in crates/perry-runtime/src/gc/tests/promote_in_place.rs -->
<!-- gc-symbol: promote_in_place_knob_parses_both_states in crates/perry-runtime/src/gc/tests/promote_in_place.rs -->

**Size selects storage, not necessarily age.** The large-object cutoffs are 16 KiB for pointer-free cells and 128 KiB for pointer-bearing cells. Eligible leaves and containers enter dedicated non-moving young storage: a minor traces their children, reclaims dead cells, or promotes survivors at the same address. Types with external backing, move hooks, or other address-stability contracts retain their specialized allocation policy.
<!-- gc-fact: LARGE_OBJECT_THRESHOLD_BYTES = 16 * 1024 in crates/perry-runtime/src/gc/types.rs -->
<!-- gc-fact: LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES = 128 * 1024 in crates/perry-runtime/src/gc/types.rs -->
<!-- gc-symbol: young_large_storage_admits in crates/perry-runtime/src/gc/types.rs -->

Admission is derived from GC type descriptors in `crates/perry-runtime/src/gc/types.rs`; allocation and collection live in `crates/perry-runtime/src/arena/allocators.rs` and `crates/perry-runtime/src/arena/young_large.rs`. Scoped JSON birth rules can keep eligible storage in the ordinary nursery beyond the normal cutoff.

The inline nursery cursor carries a permission bound at `InlineArenaState.size`.
It is zero while allocate-black is active; the physical block extent remains in
`ArenaBlock.size`. Every birth-color transition and cursor refill updates this
same bound. A successful positive-size bump therefore proves idle birth color
for a complete unpublished layout, while the refused path retains ordinary
coloring and mark seeding. Native roots still use LLVM statepoints.

For compiler-owned descriptors uniquely named in the whole-image layout plan,
fixed births initialize the header with the immutable template word from that
same plan. Opaque or ambiguous descriptors keep their checked runtime load;
no runtime shape lookup or validity structure is introduced.

## Roots, by target {#roots-by-target}

One root-set analysis feeds two lowerings:

| target | shipped precise-root lowering |
|---|---|
| 64-bit AArch64/arm64 and x86-64, including x86-64 Windows | LLVM RS4GC statepoints plus Perry's compact native stack map |
| wasm32 WASI and ARM64 Windows | Perry shadow frames |

Rooting is selected by the target. Native platforms always use LLVM
statepoints; environment controls and function-size estimates cannot select
shadow frames. Long-lived managed locals retain LLVM stack storage and appear
as direct frame locations in the statepoint stack map. The compact map records
contiguous native homes as a range, so both machine code and metadata grow
linearly with the locals and safepoints. Moving collection rewrites those
same locations before generated code reloads them.

WASI uses platform shadow frames because it has no native frame walker or
statepoint stack-map backend. ARM64 Windows lacks the required native walker;
watchOS ILP32 lacks a native map loader and currently refuses compiler emission
rather than pretending its LP64 offsets work.

Runtime-owned roots do not live in generated frames. Registered scanners visit
module globals, pending async work, caches, registries, and other side tables;
`scripts/gc_runtime_root_holders.py` keeps the inventory complete. Runtime
helpers keep temporary values in `RuntimeHandleScope`/`RuntimeHandle` and must
re-read a handle after a call that can collect.

Root owners supply the representation. Generated globals and native
statepoint homes keep JSValue words at rest; raw managed locals are boxed when
stored and unboxed after a root reload. Runtime scanners and handles distinguish
JSValues from pointer fields whose owners guarantee a GC header. Both feed one
precise marker: decode the declared value representation, admit the address,
then read the header's color and enqueue an unmarked object. Admission is O(1):
the arena region descriptor says whether the address is in this heap's region,
in a live region of another thread's heap (a Worker's, or a zero-copy
transferred cell: the root is dropped without reading its header), or outside
every arena region, where the header decides: an ARENA
header there is a producer bug, any other header is a malloc or process-lifetime
cell of this heap. Admission reads no malloc state and no collection census:
local allocations born later and local old-generation roots remain eligible.
Root providers emit only their own agent's roots (Worker records carry their
creating agent). Under `PERRY_GC_VERIFY_MARK` (and in unit tests) a root that is
neither this heap's object nor provably another heap's fails loudly: a
malformed header, an ARENA header outside this heap, or an unmarked header
outside the arena that is not one of this heap's malloc allocations. The same
verification rejects an untagged word naming one of this heap's objects in a
JSValue root, at global-root registration and at every scan. A numeric word that resembles an address remains a number;
native handle payloads are excluded by their value-encoding band. Closure
capture cells and temporary roots obey the same producer contract.

Legacy shadow-frame homes on WASI and ARM64 Windows can still mix raw pointers
and JSValues. Their source kind retains the mixed decoder and validity probe;
these are the documented untyped platform fallback. Structural header checks
in verification builds and the existing evacuation verifier check precise
roots without changing their release marking contract. Reached-block
accounting belongs to tracing the admitted object, rather than validating
every root that aliases it.

The conservative native-stack scan is not part of the production default:
`Auto` resolves to `SkipDisabled`. `PERRY_CONSERVATIVE_STACK_SCAN=full` is an
explicit diagnostic/sensitivity arm. A full scan pins ambiguous roots and
therefore makes the copying minor ineligible; it is useful evidence, not a
second normal rooting backend.

## Barriers and weak references {#barriers-and-weak-references}

Every old-to-young pointer publication must hit the remembered-set barrier.
Codegen emits barriers for generated heap stores and runtime helpers perform
the same bookkeeping for their own exact stores. A minor traces remembered old
parents instead of retracing all of old-gen.

WeakRef, WeakMap, WeakSet, and FinalizationRegistry targets are excluded from
the strong trace. The standalone collector registers weak holders. The copying
minor repairs forwarded addresses, and full/fallback collection snapshots the
holder registry and consumes a bounded number of holders per step
(`FullWeakProcessingState` in `crates/perry-runtime/src/weakref.rs`).

With `external-gc` and a version-3 host, the host follows a collection's
ordinary object edges to its weak storage. Each occupied entry keeps its
value alive while its key is live. After reaching the ephemeron fixed point,
the host clears dead entries in place. A registered symbol is an invalid
weak key. A fresh symbol can be collected, and an immortal unregistered
symbol keeps its entry alive. Arrays carry their identity token across
growth, and weak storage keeps the corresponding hash in the entry's slot.

The same host pass visits WeakRef and finalization holders through their
object fields. It clears dead targets and unregister tokens, and a live
registry queues a collected record's cleanup for the microtask pump.
<!-- gc-symbol: full_atomic_finalize_slices_weak_holders_with_tiny_budget in crates/perry-runtime/src/gc/tests/cycle_state.rs -->

## Budgets, memory pressure, and released blocks

The collector derives a heap budget, in priority order, from
`PERRY_GC_HEAP_LIMIT` (MiB), Apple embedded available-memory APIs, container
limits, then half of physical RAM. Budgets below 1 GiB scale trigger ceilings,
reclaim thresholds, nursery deferral slack, and RSS pressure thresholds down;
desktop/server defaults remain unchanged.

Platform hosts call `js_gc_memory_pressure(level)`:

- warning (`1`) requests a prompt minor;
- critical (`2+`) requests a full collection so old-gen garbage and idle arena
  blocks can be reclaimed;
- if collection is unsafe, the request is made sticky and drains at the next
  precise safepoint/allocation check.

Released regular arena blocks first enter a **per-thread LIFO reuse pool under a process-wide byte cap**. The reuse order is thread-local; the budget is not — a
single global reservation is what bounds N live agents to one allowance instead
of N of them. The cap is derived by `gc_block_pool_cap_with_budget` in
`crates/perry-runtime/src/gc/heap_budget.rs`: 64 MiB
<!-- gc-fact: BLOCK_POOL_CAP_DEFAULT_BYTES = 64 * 1024 * 1024 in crates/perry-runtime/src/gc/heap_budget.rs -->
on an unconstrained desktop/server process, scaled to one eighth of a
device/container budget with a 1 MiB floor. Overflow is returned to the
allocator, thread exit drains that thread's pool, and a critical-pressure drain
request is sticky: it survives unsafe/deferred periods and empties the pool when
the owed full collection finishes its arena reclamation. A full cycle's reclaim
tail then asks the allocator itself to release what it is holding — mimalloc's
`mi_collect` on the default `alloc-mimalloc` builds, plus glibc `malloc_trim` or
Darwin zone pressure relief for the system allocator — because a block
deallocated into mimalloc's segment cache otherwise waits for a purge the idle
program would never trigger.
<!-- gc-symbol: block_pool_cap_is_process_wide_across_live_threads in crates/perry-runtime/src/arena/tests.rs -->
<!-- gc-symbol: deferred_critical_pressure_drains_after_the_owed_full_cycle in crates/perry-runtime/src/gc/tests/block_pool_pressure.rs -->
Reported heap usage (`js_arena_stats`,
`process.memoryUsage().heapUsed`) is an exact post-collection **live census**
plus incremental deltas, not a sum of block high-water offsets.

### Idle-time reclaim

Every automatic collection above is scheduled by allocation, so a program that
bursts and then goes quiet keeps whatever the last mid-burst cycle left in
old-gen until the next burst. The idle-time reclaim
(`crates/perry-runtime/src/gc/idle_reclaim.rs`) closes that gap at the event
loop's park site. When the loop is about to sleep — no notify, no microtask, no
timer due — and at least one collection the reducer did not start itself has
completed since its last full, and 3000 ms
<!-- gc-fact: IDLE_RECLAIM_QUIET_MS = 3_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
have passed since that collection was observed, it opens a full budgeted cycle
with the block-pool drain armed and steps it in 4000 µs
<!-- gc-fact: IDLE_RECLAIM_SLICE_US = 4_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
slices, returning to the loop the moment a wake is pending. Two reducer fulls
are never closer than 10000 ms
<!-- gc-fact: IDLE_RECLAIM_MIN_INTERVAL_MS = 10_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
apart. A full that lowers old-gen occupancy by less than 5 percent
<!-- gc-fact: IDLE_RECLAIM_PRODUCTIVE_PCT = 5 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
of what it started with (or by less than 4 MiB
<!-- gc-fact: IDLE_RECLAIM_PRODUCTIVE_MIN_BYTES = 4 * 1024 * 1024 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
) doubles the number of collections required before the next attempt, up to 32
<!-- gc-fact: IDLE_RECLAIM_MAX_BACKOFF_SHIFT = 5 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
(two to that power); a productive full resets the requirement to one. The same
slicing finishes a budgeted cycle the pacer left open when the mutator went
quiet.

Arena capacity has a second re-arm signal because returning a proven-empty
block deliberately takes two full collection observations, while the activity
clock above excludes the reducer's own fulls. Above a 32 MiB capacity floor,
<!-- gc-fact: ARENA_RIGHT_SIZE_MIN_CAPACITY_BYTES = 32 * 1024 * 1024 in crates/perry-runtime/src/gc/arena_right_size.rs -->
two consecutive post-collection live/capacity readings
<!-- gc-fact: ARENA_RIGHT_SIZE_LOW_COLLECTIONS = 2 in crates/perry-runtime/src/gc/arena_right_size.rs -->
at or below 50 percent
<!-- gc-fact: ARENA_RIGHT_SIZE_TRIGGER_PCT = 50 in crates/perry-runtime/src/gc/arena_right_size.rs -->
open a bounded right-size episode. It grants only enough idle fulls to reach
two full observations
<!-- gc-fact: ARENA_RIGHT_SIZE_FULL_OBSERVATIONS = 2 in crates/perry-runtime/src/gc/arena_right_size.rs -->
(counting any full already in the low-utilization streak), and stops early once
live data reaches 60 percent of capacity.
<!-- gc-fact: ARENA_RIGHT_SIZE_TARGET_PCT = 60 in crates/perry-runtime/src/gc/arena_right_size.rs -->
After a bounded episode, stable low occupancy cannot immediately repeat it: a
new episode re-arms only after utilization reaches 70 percent
<!-- gc-fact: ARENA_RIGHT_SIZE_REARM_PCT = 70 in crates/perry-runtime/src/gc/arena_right_size.rs -->
or capacity grows by at least both 25 percent and 8 MiB.
<!-- gc-fact: ARENA_RIGHT_SIZE_REARM_GROWTH_PCT = 25 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_REARM_GROWTH_MIN_BYTES = 8 * 1024 * 1024 in crates/perry-runtime/src/gc/arena_right_size.rs -->
That hysteresis preserves burst headroom and prevents an unreleasably
fragmented heap from buying a full every ten seconds. The right-size debt still
passes through the reducer's quiet, rate, wake, and work-budget gates.
<!-- gc-symbol: sustained_arena_slack_gets_one_bounded_followup_without_mutator_activity in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->

`PERRY_GC_DIAG=1` reports the reducer's counters on the
`[gc-idle-reclaim]` exit line, and `PERRY_GC_IDLE_RECLAIM=0` disables it.
<!-- gc-symbol: idle_reclaim_runs_a_full_at_the_park_when_owed in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->
<!-- gc-symbol: kill_switch_off_leaves_the_heap_alone in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->

## Supported controls

These are the operational controls most useful outside collector development:

| knob | purpose |
|---|---|
| `PERRY_GEN_GC=0` | bisection fallback to full mark-sweep |
| `PERRY_WRITE_BARRIERS=0` | compile/runtime barrier bisection; also forces full mark-sweep |
| `PERRY_GC_SCAVENGE=0` | disable direct nursery scavenging for pacing comparison |
| `PERRY_GC_PROMOTE_IN_PLACE=0` | revert whole-block promotion to object-by-object evacuation |
| `PERRY_GC_RESTORE_DIRTY_PAGES=0` | walk whole owners in the post-minor coverage restore (`verify`: both walks, compared) |
| `PERRY_GC_SCAVENGE_NURSERY_MB=N` | set the base nursery cap |
| `PERRY_GC_TENURING_SURVIVALS_MAX=N` | ceiling of the adaptive tenuring threshold's occupancy rule (default 3, clamped to 2..4; `4` is the previous climb); the survival-rate lock is unaffected |
| `PERRY_GC_HEAP_LIMIT=N` | override the process heap budget in MiB |
| `PERRY_CONSERVATIVE_STACK_SCAN=full` | diagnostic full native-stack scan; disables copying |
| `PERRY_GC_TRACE=1` | emit structured per-cycle trace records |
| `PERRY_GC_DIAG=1` | emit human-readable collector diagnostics (per cycle, plus `[gc-trigger]`/`[gc-full]`/`[gc-budgeted]`/`[gc-charge]` decision and charge attribution and the per-minor `[gc-survival]` root attribution) |
| `PERRY_ALLOC_SITE_SAMPLE=N` | sample the arena allocation-site histogram every N bytes (`[alloc-site]`); `1`/`on` selects the default interval |

Rooting stress uses `PERRY_GC_SCHEDULE_SEED`,
`PERRY_GC_SCHEDULE_RATE`, `PERRY_GC_SCHEDULE_ALLOC_KB`,
`PERRY_GC_FORCE_EVACUATE`, `PERRY_GC_VERIFY_EVACUATION`,
`PERRY_GC_PROTECT_FROMSPACE`, `PERRY_GC_PROTECT_FROMSPACE_DEPTH`,
`PERRY_GC_FROMSPACE_SCAN`, `PERRY_GC_FROMSPACE_SCAN_ABORT`,
`PERRY_GC_PROTECT_OLD_SWEEP` and `PERRY_GC_BUDGETED_OLD_RECLAIM`. Their exact
contracts and non-vacuity requirements live in the
[rooting invariant](gc-rooting-invariant.md). Research/bisection controls such
as `PERRY_GC_INCREMENTAL`, `PERRY_GC_IDLE_RECLAIM`,
`PERRY_GC_MAJOR_PACING_FLOOR_MB`, `PERRY_GC_MAJOR_PACING_GROWTH`,
`PERRY_GC_MOVING_SAFEPOINT`, `PERRY_GC_MOVING_LOOP_POLLS`,
`PERRY_GC_SAFEPOINT_ONLY`, and `PERRY_STACKMAP_WALKER` are accepted but are not
additional supported collector modes.

`scripts/check_gc_env_knobs.py` derives the accepted names from live
runtime/codegen/compiler parsers and rejects a current document, executable
script, workflow, or translation catalog that names a deleted knob.
`scripts/check_gc_doc_claims.py` does the same job for the rest of this page:
every path it cites must exist, every number carries a `gc-fact` marker naming
the constant it came from, and the marker is compared against that constant.
Several behavioural claims above additionally carry a `gc-symbol` marker naming
the **test** that proves them — weak-holder slicing, the process-wide pool cap,
the sticky critical-pressure drain, and in-place promotion. Deleting or renaming
one of those tests fails `lint`, and changing the behaviour fails `cargo-test`;
neither can go quiet while this page keeps claiming the old thing.

## Validation and CI authority

As of 2026-08-16, branch protection requires exactly one status, `pr-gate` — the
fan-in of `test.yml`'s PR tier (see `docs/src/testing/ci-tiers.md`; the tier
policy is `scripts/ci_plan.py`). The GC-specific coverage is split deliberately:

| check | where it runs | required status |
|---|---|---|
| root-holder custody, GC-knob drift, and this page's path/number claims | `test.yml` → `lint` | yes (via `pr-gate`) |
| runtime unit suite and `run_memory_stability_tests.sh` four-mode matrix | `test.yml` → `cargo-test` | yes (via `pr-gate`; the PR tier is diff-scoped, the sweep/full tiers run the workspace) |
| GC × representation-selection matrix, rooting-bug instruments, write-barrier stress | `test.yml` → `gc-stress` | yes (via `pr-gate`; PR subset on PRs, full matrix in the sweep) |
| emitted root dominance, including native statepoint IR | `gc-root-dominance.yml` | not branch-required; PR arm opt-in via `run-extended-tests`, six-hourly on `main` |
| pinned collector counters/RSS/wall matrix | `gc-ratchet.yml` | not branch-required; PR arm opt-in via `run-extended-tests`, six-hourly on `main` |
| thread-local mechanism/policy budget | `tls-budget.yml` | not branch-required; PR arm opt-in via `run-extended-tests`, six-hourly on `main` |

Useful local preflight commands:

```bash
python3 scripts/check_gc_env_knobs.py --self-test
python3 scripts/check_gc_env_knobs.py
python3 scripts/check_gc_doc_claims.py --self-test
python3 scripts/check_gc_doc_claims.py
python3 scripts/gc_runtime_root_holders.py --self-test
python3 scripts/gc_runtime_root_holders.py
python3 scripts/gc_root_dominance_check.py --self-test
RUST_TEST_THREADS=1 cargo test -p perry-runtime --lib
```

The dedicated performance/rooting workflows have broader compiler and host
requirements; their workflow files are the authority for exact commands and
relevance filters.

## Historical evidence

- [Generational GC plan][generational-plan]: original design and
  phase-by-phase landing log.
- [Statepoint GC experiment][statepoint-experiment]: chronological
  prototype measurements and corrections leading to the native-root default.
- [GC rooting invariant](gc-rooting-invariant.md): current codegen soundness
  rule, checker modes, known blind spots, and debugging instruments.
- [Memory Model](memory-model.md): NaN-boxing, allocation representation, and
  platform memory-tooling notes.

[generational-plan]: https://github.com/PerryTS/perry/blob/main/docs/generational-gc-plan.md
[statepoint-experiment]: https://github.com/PerryTS/perry/blob/main/docs/statepoint-gc-experiment.md
