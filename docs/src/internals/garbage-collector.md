# Garbage collector

How the collector of a compiled program works: what a collection does, how it finds roots, and which
switches change it. Read this before you change `crates/perry-runtime/src/gc/` or
`crates/perry-runtime/src/arena/`. The values and the heap it works on are in [Memory
model](memory-model.md).

- [When the collector runs](gc-pacing.md): triggers, sizes, memory pressure, idle time.
- [The GC rooting invariant](gc-rooting-invariant.md): what emitted code and runtime code owe it.
- [Finding a rooting bug](gc-rooting-checks.md): the checker and the instruments.
- [How long one step can take](gc-step-bounds.md): what a time budget bounds.

Each thread has its own heap and its own collector, with a nursery for new objects and an old
generation. An allocation carries an 8-byte `GcHeader`.

## The three collections

New objects enter nursery blocks of one aligned region (2 MiB on Linux, 1 MiB elsewhere).

<!-- gc-fact: ALIGN = 2 * 1024 * 1024 in crates/perry-runtime/src/arena/region.rs -->

1. **Copying minor.** At a precise safepoint, live young objects are copied, roots and heap slots
   are rewritten, and whole blocks are reset. Survivors that are old enough move to `OLD_ARENA`.
   This is the normal nursery collection.
2. **Non-moving minor.** Where a reference cannot be moved safely, the nursery is marked and swept
   in place. Collections in small steps also do not move. Objects age here through the flags
   `HAS_SURVIVED` and then `TENURED`.
3. **Full mark-sweep.** Traces both generations. Reached through major pacing, critical memory
   pressure, `gc()`, or `PERRY_GEN_GC=0`.

**No collection runs inside a lifecycle hook** (`async_hooks.createHook`, `v8.promiseHooks`). The
runtime emits a hook from the middle of its own work, so the hook runs in a `HookWindow`
(`gc/policy/hook_window.rs`). A request made inside it, `gc()` included, is owed to the next precise
safepoint. What one hook call allocates therefore stays until that call returns.

## Aging and promotion {#aging-promotion-and-where-an-object-is-born}

The copying minor stores an exact age in the header. How many survivals promote an object is
**adaptive**: the largest number whose expected survivors still fit, between 2 and 3. It drops to 1,
promotion on the first copy, when the measured survival rate shows that waiting filters nothing.
`PERRY_GC_TENURING_SURVIVALS_MAX=4` allows the header's limit of 4;
`PERRY_GC_TENURING_SURVIVALS=<n>` fixes the number. `gc/tenuring.rs` is the definition.

<!-- gc-fact: OCCUPANCY_MIN_SURVIVALS = 2 in crates/perry-runtime/src/gc/tenuring.rs -->
<!-- gc-fact: OCCUPANCY_MAX_SURVIVALS = 3 in crates/perry-runtime/src/gc/tenuring.rs -->
<!-- gc-fact: GC_COPY_PROMOTION_SURVIVALS = 4 in crates/perry-runtime/src/gc/layout.rs -->

While the first sample of nursery growth waits for its survivors, a parent with pointers stays young
for one more round. Otherwise it could become old before the sample arrives and keep fresh children
alive after its own death.

**Whole blocks can change generation in place.** When the last cycle found at least 95% of the young
bytes alive, the next copying minor relabels the blocks as old and copies nothing. At 98% it does
not even trace, and takes every object on the block as live. Two budgets limit the garbage that this
keeps: 32 MiB of promoted dead bytes and 128 MiB promoted without a trace. A full collection resets
both. The switches that exist to make objects move, such as `PERRY_GC_FORCE_EVACUATE`, turn this
path off.

<!-- gc-fact: PROMOTE_SURVIVAL_THRESHOLD_PERMILLE = 950 in crates/perry-runtime/src/gc/promote_in_place.rs -->
<!-- gc-fact: UNTRACED_PROMOTION_SURVIVAL_PERMILLE = 980 in crates/perry-runtime/src/gc/promote_in_place.rs -->
<!-- gc-fact: PROMOTED_DEAD_BUDGET_BYTES = 32 * 1024 * 1024 in crates/perry-runtime/src/gc/promote_in_place.rs -->
<!-- gc-fact: UNTRACED_PROMOTION_BUDGET_BYTES = 128 * 1024 * 1024 in crates/perry-runtime/src/gc/promote_in_place.rs -->
<!-- gc-symbol: in_place_promotion_leaves_the_object_at_its_address_in_old_gen in crates/perry-runtime/src/gc/tests/promote_in_place.rs -->
<!-- gc-symbol: promote_in_place_knob_parses_both_states in crates/perry-runtime/src/gc/tests/promote_in_place.rs -->

**Large objects get storage of their own**, which never moves: from 16 KiB without pointers and from
128 KiB with pointers. They are still young: a minor traces them and frees or promotes them where
they are. Types with memory outside the heap or an address that must stay keep their own allocation.
Admission comes from the type descriptors in `gc/types.rs`.

<!-- gc-fact: LARGE_OBJECT_THRESHOLD_BYTES = 16 * 1024 in crates/perry-runtime/src/gc/types.rs -->
<!-- gc-fact: LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES = 128 * 1024 in crates/perry-runtime/src/gc/types.rs -->
<!-- gc-symbol: young_large_storage_admits in crates/perry-runtime/src/gc/types.rs -->

**Inline allocation has a permission bound.** `InlineArenaState.size` is zero while new objects must
be born marked; the real extent of the block is `ArenaBlock.size`. A bump that succeeds therefore
proves that no birth color is owed. Every change of the birth color and every refill updates this
bound.

Old-generation pages can also be defragmented, but only with `PERRY_GC_OLD_DEFRAG=1`: no workload in
the corpus exercises it.

## Roots, by target {#roots-by-target}

| Target | Roots of generated code |
|---|---|
| 64-bit ARM and x86-64, including x86-64 Windows | LLVM statepoints and Perry's compact stack map |
| WASI and ARM64 Windows | Perry's shadow frames, because there is no native frame walker |
| 32-bit watchOS (`arm64_32`) | None: the compiler refuses to emit code |

The target decides; no setting changes it. Long-lived managed locals stay in stack storage, and the
stack map records them as frame locations. A moving collection rewrites those locations before the
code loads them again.

Roots that belong to the runtime (module globals, pending async work, caches, registries) are
visited by registered scanners. `scripts/check/gc_runtime_root_holders.py` keeps that inventory
complete. Runtime helpers keep temporary values in a `RuntimeHandleScope` and must read a handle
again after a call that can collect.

**The owner of a root says what it holds.** Global roots and statepoint homes hold JSValue words.
Other scanners hold pointers whose owner guarantees a header. One marker serves both: it decodes the
declared form, admits the address, and then reads the header.

Admission takes constant time. The region of the address says whether it belongs to this heap, to
another thread's heap (then the root is dropped, and its header is not read), or to none. Outside
every region, an `ARENA` header is a fault of the producer, and any other header is a malloc or
permanent cell. `PERRY_GC_VERIFY_MARK` turns a root that is neither ours nor another heap's into a
panic, as the unit tests do. A number that looks like an address stays a number.

Shadow frames can still mix raw pointers and JSValues, so their source keeps a decoder that probes.

The native stack is not scanned conservatively. `PERRY_CONSERVATIVE_STACK_SCAN=full` does it as a
diagnostic: it pins whatever looks like a pointer, so the copying minor cannot run.

## Write barriers {#barriers-and-weak-references}

A minor does not trace the old generation. It traces the old parents in the **remembered set**. So
every store of a young pointer into an old object must go through the barrier. Codegen emits it for
generated stores, and the runtime helpers do it for theirs. With `PERRY_WRITE_BARRIERS=0` the
runtime falls back to full mark-sweep, because minors would not be sound.

After a minor clears the set, it derives it again from the pages that were dirty. An old parent's
own slots are described by their page, so a slot on a clean page owes nothing, and a large array
costs its dirty pages and not its size. Slots outside the parent's body and malloc parents are
walked whole. `PERRY_GC_RESTORE_DIRTY_PAGES=verify` runs both walks and compares them.

<!-- gc-symbol: the_bounded_walk_visits_only_slots_on_dirty_pages in crates/perry-runtime/src/gc/tests/restore_walk.rs -->
<!-- gc-symbol: young_children_of_a_multi_page_old_array_survive_copying_minors in crates/perry-runtime/src/gc/tests/restore_walk.rs -->

## Weak references

The targets of `WeakRef`, `WeakMap`, `WeakSet` and `FinalizationRegistry` are not part of the strong
trace. A copying minor repairs the addresses of objects that moved. A full collection processes a
limited number of weak holders in each step (`FullWeakProcessingState` in
`crates/perry-runtime/src/weakref.rs`). A minor cannot know whether an old holder that it did not
mark is live: it clears the targets that died and leaves the cleanup callbacks to a full.

<!-- gc-symbol: full_atomic_finalize_slices_weak_holders_with_tiny_budget in crates/perry-runtime/src/gc/tests/cycle_state.rs -->

The value of a `WeakMap` entry is alive only while its key is; see [WeakMap and WeakSet
storage](weak-collections.md).

With the `external-gc` feature the host's collector does this work: it follows the object edges to
the weak storage, reaches the same fixed point, clears dead entries in place, and a live registry
queues its cleanup for the microtask pump.

## What a full does cheaply

These shortcuts must stay equal to the plain form. Each has a test that compares the two.

- **A dead block is reclaimed without visiting its objects**, when its mark bitmap is clear and no
  object in it needs work in the sweep: no finalizer, no pin, no forwarding.
- **An address is resolved by parsing only its block.** There is no table of object starts.
- **The remembered set is rebuilt during marking**, so the old generation is not walked twice.
- **The sweep parses each block itself** and adds up consecutive small objects of a page before it
  writes the page's numbers.
- **An object without pointers is marked and not queued**, unless it forwards.

<!-- gc-symbol: a_wholly_dead_block_is_reclaimed_without_visiting_its_objects in crates/perry-runtime/src/gc/tests/dead_block_reclaim.rs -->
<!-- gc-symbol: a_dead_block_with_an_object_owing_sweep_work_is_still_visited in crates/perry-runtime/src/gc/tests/dead_block_reclaim.rs -->
<!-- gc-symbol: conservative_resolution_matches_an_independent_arena_walk in crates/perry-runtime/src/gc/tests/conservative_resolve.rs -->
<!-- gc-symbol: a_full_mark_remembers_an_unbarriered_young_edge in crates/perry-runtime/src/gc/tests/full_mark_remembered.rs -->
<!-- gc-symbol: dropping_one_folded_entry_fails_young_edge_coverage in crates/perry-runtime/src/gc/tests/full_mark_remembered.rs -->
<!-- gc-symbol: the_whole_block_sweep_matches_the_per_object_sweep in crates/perry-runtime/src/gc/tests/sweep_whole_block.rs -->
<!-- gc-symbol: full_sweep_page_accounting_matches_the_planted_liveness in crates/perry-runtime/src/gc/tests/sweep_page_tally.rs -->
<!-- gc-symbol: a_hole_in_a_live_block_reaches_the_free_list in crates/perry-runtime/src/gc/tests/sweep_hole_rebuild.rs -->
<!-- gc-symbol: a_dead_object_on_a_described_page_leaves_the_page_accounting_exact in crates/perry-runtime/src/gc/tests/sweep_described_runs.rs -->
<!-- gc-symbol: unqueued_leaf_marks_keep_leaves_and_a_forwarded_leaf_still_hops in crates/perry-runtime/src/gc/tests/leaf_marks.rs -->
<!-- gc-symbol: a_full_skips_a_weak_holders_weak_slot_through_the_per_object_fact in crates/perry-runtime/src/gc/tests/mark_slot_hoists.rs -->

Collections in steps, minors, the most recent general blocks and the long-lived arena visit each
object.

## Switches

| Variable | Effect |
|---|---|
| `PERRY_GEN_GC=0` | Full mark-sweep only, to find out whether a fault comes from the generations |
| `PERRY_WRITE_BARRIERS=0` | No barriers, at compile time and at run time; also forces full mark-sweep |
| `PERRY_GC_SCAVENGE=0` | Nursery pressure does not start a minor directly |
| `PERRY_GC_SCAVENGE_NURSERY_MB=N` | Base size of the nursery |
| `PERRY_GC_PROMOTE_IN_PLACE=0` | Copies objects instead of relabelling blocks |
| `PERRY_GC_RESTORE_DIRTY_PAGES=0` | Walks whole parents after a minor (`verify`: both walks, compared) |
| `PERRY_GC_TENURING_SURVIVALS_MAX=N` | Upper limit of the adaptive age, 2 to 4 |
| `PERRY_GC_HEAP_LIMIT=N` | Heap budget of the process in MiB |
| `PERRY_CONSERVATIVE_STACK_SCAN=full` | Scans the native stack; no copying |
| `PERRY_GC_TRACE=1` | One structured record for each collection |
| `PERRY_GC_DIAG=1` | The same for people, with the reason for each collection |
| `PERRY_ALLOC_SITE_SAMPLE=N` | Samples which code allocates, every N bytes (`1`: the default interval) |

The variables that provoke rooting faults are in [Finding a rooting
bug](gc-rooting-checks.md#instruments), and the rest in [Environment variables for work on
Perry](../contributing/environment-variables.md).

## Checks on a change

- `scripts/check/check_gc_env_knobs.py` compares the variables that documents and scripts name with
  the ones the code reads.
- `scripts/check/check_gc_doc_claims.py` compares this page with the code. A number has a `gc-fact`
  marker that names its constant. A claim about behavior can have a `gc-symbol` marker that names
  the test that proves it.
- `cargo test --profile perry-dev -p perry-runtime` runs the unit tests.
- The `gc-stress` job of `test.yml` runs programs under the collector's modes and is part of
  `pr-gate`. The suites of `gc.yml` (rooting, retention, moving collections) run on a schedule, and
  on a pull request with the `run-extended-tests` label; they do not block a merge.
