# When the collector runs

What starts a collection, how much a program allocates between two of them, and when memory goes back
to the system. For people who change `gc/policy.rs`, `gc/heap_budget.rs`, `gc/idle_reclaim.rs` or
`pheap/` in `crates/perry-runtime/src/`. What a collection does is in [Garbage
collector](garbage-collector.md).

`gc_check_trigger` runs when a thread takes new memory for its heap and on every `gc_malloc`. It asks
whether a young collection is due, whether there are too many malloc cells, whether the old objects
have outgrown their last live size, and whether somebody asks for a collection (`gc()`, or the system
because memory is short). Nearly always the answer is no.
<!-- gc-symbol: gc_check_trigger in crates/perry-runtime/src/gc/policy.rs -->

A due collection runs from start to end on the thread that owns the heap.

## The young window

The young window is what a thread allocates between two young collections. It is the square root of
two numbers multiplied: the cells that the last collections found alive (the smaller of two
readings), and the pages that the heap holds. The result is counted in pages and is never below one
region of 2 MiB. Much that survives, or a large heap, makes collections rarer. `PHEAP_YOUNG=N` sets
the window to N regions.
<!-- gc-symbol: trace3_window_bytes in crates/perry-runtime/src/pheap/mod.rs -->
<!-- gc-fact: REGION = 2 << 20 in crates/perry-runtime/src/pheap/region.rs -->

## The heap budget and memory pressure

The budget comes from the first of these that exists: `PERRY_GC_HEAP_LIMIT` (MiB), the available
memory that iOS and its relatives report, the container's limit, half of the physical memory. A
budget below 1 GiB scales the thresholds down.

A platform calls `js_gc_memory_pressure(level)`:

- **Warning (1).** With no generated frame live it runs a minor at once. Otherwise it lowers the
  trigger, and the minor runs at the next check if the nursery holds at least one block.
- **Critical (2 or more).** It asks for a full collection and for the free blocks to be released.
- If a collection is not safe at that moment, the request stays until it is.

## Free memory

After a full collection an empty page goes back to the pool of the heap, and an empty region is
unmapped. The runtime also tells the allocator to release what it holds: a block given back to
mimalloc would otherwise wait for a purge that an idle program never causes.

The heap size that a program sees (`process.memoryUsage().heapUsed`) is the live size counted after
the last collection plus what was allocated since. It is not the size of the regions.

## Idle time

Allocation starts all the collections above, so a program that works hard and then waits would keep
its garbage. `gc/idle_reclaim.rs` collects when the event loop is about to sleep:

- at least one collection has finished since its own last full, and 3000 ms have passed since;
- two of its fulls are at least 10000 ms apart;
- a full that frees less than 5 percent of the old objects, or less than 4 MiB, doubles the
  number of collections it waits for, up to 32 (two to that power). A useful one sets it back to
  one.

<!-- gc-fact: IDLE_RECLAIM_QUIET_MS = 3_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_MIN_INTERVAL_MS = 10_000 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_PRODUCTIVE_PCT = 5 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_PRODUCTIVE_MIN_BYTES = 4 * 1024 * 1024 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-fact: IDLE_RECLAIM_MAX_BACKOFF_SHIFT = 5 in crates/perry-runtime/src/gc/idle_reclaim.rs -->
<!-- gc-symbol: idle_reclaim_runs_a_full_at_the_park_when_owed in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->
<!-- gc-symbol: kill_switch_off_leaves_the_heap_alone in crates/perry-runtime/src/gc/tests/idle_reclaim.rs -->

`PERRY_GC_IDLE_RECLAIM=0` turns it off.

## Seeing it

`PERRY_GC_LOG=1` prints one `[gc-log]` line for each collection. `PERRY_GC_DIAG=1` prints the reason
for each collection, and `[gc-idle-reclaim]` at exit. `PHEAP_EXIT_REPORT=1` prints the counts of the
page heap at exit.
