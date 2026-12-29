# When the collector runs

What starts a collection, how large the nursery gets, and when memory goes back to the system. For
people who change `gc/policy.rs`, `gc/tenuring.rs`, `gc/heap_budget.rs` or `gc/idle_reclaim.rs` in
`crates/perry-runtime/src/`. What a collection does is in [Garbage collector](garbage-collector.md).

`gc_check_trigger` runs on every `gc_malloc` and every time an arena block fills. It answers four
questions: has the nursery reached its limit, are there too many malloc cells, has the old
generation outgrown its last live size, and does somebody ask for a collection (`gc()`, or the
system because memory is short).

Nearly always the answer is no. That answer leaves a watermark: until the malloc count or the
nursery offset crosses it, the next check is two loads and two compares. Every other input clears
the watermark when it changes. The unit tests compute the full answer each time and compare.

<!-- gc-symbol: repeated_gc_malloc_is_answered_by_the_fast_path in crates/perry-runtime/src/gc/tests/trigger_watermark.rs -->
<!-- gc-symbol: a_watermark_the_ladder_disagrees_with_trips_the_verifier in crates/perry-runtime/src/gc/tests/trigger_watermark.rs -->

## The nursery limit

The base is 16 MiB (`PERRY_GC_SCAVENGE_NURSERY_MB`). The real limit is counted in quarters of the
base. A thread starts with one quarter and stays there while little survives. While more than 4% of
the limit survives, it doubles step by step, up to four times the base; below 1% it shrinks again. A
larger nursery gives objects time to die, which matters more than the fixed cost of a minor when
many survive.

<!-- gc-fact: SCAVENGE_NURSERY_CAP_DEFAULT_MB = 16 in crates/perry-runtime/src/gc/policy/nursery_cap.rs -->
<!-- gc-fact: NURSERY_CAP_SCALE_UNIT = 4 in crates/perry-runtime/src/gc/tenuring.rs -->
<!-- gc-fact: NURSERY_CAP_SCALE_MIN = 1 in crates/perry-runtime/src/gc/tenuring.rs -->
<!-- gc-fact: NURSERY_CAP_SCALE_MAX = 16 in crates/perry-runtime/src/gc/tenuring.rs -->

The survivor target, the floor for promoted cohorts and the allocation census stay tied to the base.
They measure lifetimes in allocated bytes, and a small nursery must not shorten them.

**Large young leaves** (objects without pointers, in storage of their own) can be collected without
moving small objects, but only after looking at all the small ones. This is due only when the
nursery and the leaves together reach the allocation window and the leaves fill at least a quarter
of it. Otherwise a nearly full nursery would pay for a whole census at each new leaf. The limit for
small objects applies independently.

With small occupancy below limit `C`, survivor occupancy `S` and window `W`, young memory stays
below `max(S + W, C + ceil(W / 4))` between collections, and so below `2 * C`.

<!-- gc-symbol: near_full_eden_coalesces_repeated_leaf_censuses_from_owed_checks in crates/perry-runtime/src/gc/tests/leaf_census_coalescing.rs -->
<!-- gc-symbol: coalescing_cannot_grow_small_or_leaf_occupancy_past_the_bound in crates/perry-runtime/src/gc/tests/leaf_census_coalescing.rs -->

## When a full is due

Major pacing compares the old generation with its size after the last full. A promotion raises that
baseline, so objects that were promoted and then died are invisible to it. A loop that parses one
document after another does exactly this.

So a full is also due when the bytes promoted since the last full reach the larger of one base
nursery and the live old generation. This is asked only after a nursery minor at a precise
safepoint. A full that reclaims less than half of these bytes doubles the bound, at most three
times; a useful one sets it back. A heap whose data stays alive therefore pays for few of them.

<!-- gc-symbol: a_cohort_full_after_a_promotion_reclaims_the_promoted_object_that_died in crates/perry-runtime/src/gc/tests/promoted_cohort.rs -->
<!-- gc-symbol: a_retaining_promotion_schedule_pays_a_bounded_number_of_futile_cohort_fulls in crates/perry-runtime/src/gc/tests/promoted_cohort.rs -->

## The heap budget and memory pressure

The budget comes from the first of these that exists: `PERRY_GC_HEAP_LIMIT` (MiB), the available
memory that iOS and its relatives report, the container's limit, half of the physical memory. A
budget below 1 GiB scales the thresholds down.

A platform calls `js_gc_memory_pressure(level)`:

- **Warning (1).** With no generated frame live it runs a minor at once. Otherwise it lowers the
  trigger, and the minor runs at the next check if the nursery holds at least one block.
- **Critical (2 or more).** It asks for a full collection and for the free blocks to be released.
- If a collection is not safe at that moment, the request stays until it is.

## Free blocks

Freed blocks go to a pool of the thread, under one limit **for the whole process**, so many threads
do not multiply it. The limit is 64 MiB on a desktop or server, and one eighth of a device's or
container's budget, at least 1 MiB. What does not fit goes back to the allocator. A thread that ends
empties its pool. Critical pressure empties it after the full that is owed.

<!-- gc-fact: BLOCK_POOL_CAP_DEFAULT_BYTES = 64 * 1024 * 1024 in crates/perry-runtime/src/gc/heap_budget.rs -->
<!-- gc-symbol: block_pool_cap_is_process_wide_across_live_threads in crates/perry-runtime/src/arena/tests.rs -->
<!-- gc-symbol: deferred_critical_pressure_drains_after_the_owed_full_cycle in crates/perry-runtime/src/gc/tests/block_pool_pressure.rs -->

After a full, the runtime also tells the allocator to release what it holds: a block given back to
mimalloc would otherwise wait for a purge that an idle program never causes.

The heap size that a program sees (`process.memoryUsage().heapUsed`) is the live size counted after
the last collection plus what was allocated since. It is not the size of the blocks.

## Idle time

Allocation starts all the collections above, so a program that works hard and then waits would keep
its garbage. `gc/idle_reclaim.rs` collects when the event loop is about to sleep:

- at least one collection has finished since its own last full, and 3000 ms have passed since;
- it works in slices of 4000 µs and returns to the loop as soon as there is something to do;
- two of its fulls are at least 10000 ms apart;
- a full that frees less than 5 percent of the old generation, or less than 4 MiB, doubles the
  number of collections it waits for, up to 32 (two to that power). A useful one sets it back to
  one.

<!-- gc-fact: IDLE_RECLAIM_QUIET_MS = 3_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_SLICE_US = 4_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_MIN_INTERVAL_MS = 10_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_PRODUCTIVE_PCT = 5 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_PRODUCTIVE_MIN_BYTES = 4 * 1024 * 1024 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_MAX_BACKOFF_SHIFT = 5 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-symbol: idle_reclaim_runs_a_full_at_the_park_when_owed in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->
<!-- gc-symbol: kill_switch_off_leaves_the_heap_alone in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->

It also finishes a collection in steps that was left open. `PERRY_GC_IDLE_RECLAIM=0` turns it off.

**A heap that is mostly empty** needs one more rule, because an empty block is released only after
two full collections have seen it empty. Above 32 MiB of capacity, two collections in a row with at
most 50 percent in use allow idle fulls until two have looked, or until 60 percent is in use. This
happens again only after use reaches 70 percent, or after the capacity grows by both 25 percent and
8 MiB. So a fragmented heap that cannot shrink does not buy a full every ten seconds.

<!-- gc-fact: ARENA_RIGHT_SIZE_MIN_CAPACITY_BYTES = 32 * 1024 * 1024 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_LOW_COLLECTIONS = 2 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_TRIGGER_PCT = 50 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_FULL_OBSERVATIONS = 2 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_TARGET_PCT = 60 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_REARM_PCT = 70 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_REARM_GROWTH_PCT = 25 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-fact: ARENA_RIGHT_SIZE_REARM_GROWTH_MIN_BYTES = 8 * 1024 * 1024 in crates/perry-runtime/src/gc/arena_right_size.rs -->
<!-- gc-symbol: sustained_arena_slack_gets_one_bounded_followup_without_mutator_activity in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->

## Seeing it

`PERRY_GC_DIAG=1` prints the reason for each collection on its `[gc-trigger]` line, a
`[gc-promoted-cohort]` line for each full that promotions caused, `[gc-nursery-policy]` lines for
changes of the nursery, and `[gc-idle-reclaim]` at exit.
