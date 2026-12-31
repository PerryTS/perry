# Garbage collector

Perry uses a per-thread, tracing, generational collector on a **non-moving page
heap**. An object keeps its address for its whole life and grows old in place.
JavaScript values are NaN-boxed and every allocation carries an 8-byte
`GcHeader`. The heap is `crates/perry-runtime/src/pheap/`; triggers, roots and
the trace are in `crates/perry-runtime/src/gc/`.

Read this before you change `crates/perry-runtime/src/gc/`, `crates/perry-runtime/src/pheap/` or
`crates/perry-runtime/src/arena/`. The values are described in [Memory model](memory-model.md).

- [When the collector runs](gc-pacing.md): triggers, memory pressure, idle time.
- [The GC rooting invariant](gc-rooting-invariant.md): what emitted code and runtime code owe it.
- [Finding a rooting bug](gc-rooting-checks.md): the checkers and the instruments.

The `gc-fact` and `gc-symbol` comments on this page are checked against the
source by `scripts/check/check_gc_doc_claims.py`.

## The heap {#heap}

Each thread has its own heap. Memory is taken from the system in regions of
2 MiB
<!-- gc-fact: REGION = 2 << 20 in crates/perry-runtime/src/pheap/region.rs -->
and divided into heap pages of 4 KiB.
<!-- gc-fact: PAGE = 4096 in crates/perry-runtime/src/pheap/classes.rs -->

- A cell of up to 2048 bytes, header included,
  <!-- gc-fact: MAX_SMALL_BYTES = 2048 in crates/perry-abi/src/pheap_classes.rs -->
  lives on a page that holds one size class. There are 31 classes.
  <!-- gc-fact: SMALL_CLASSES = 31 in crates/perry-abi/src/pheap_classes.rs -->
  Kinds with a finalize hook have pages of their own.
- A larger cell gets a run of whole pages.
- Allocation takes the next free cell of the class's current page, and moves to
  another page when that run is used up.
- Mark, age and born bits are kept per cell, outside the object.

Some objects live outside the page heap, in `gc_malloc` allocations. The same
collection marks them; a full collection sweeps them.

No object is moved. Some operations do give a value new storage: growing an
array can leave a forwarding stub at the old address. Use the pointer such an
operation returns.

## Generations and collections {#collections}

A cell is new when it is allocated, a survivor after it is reached by one young
collection, and old when a young collection reaches it a second time. Promotion
changes bits, not the address.

**A young collection** frees the new cells and survivors it does not reach. It
starts from the roots and from the remembered parents, and stops at old cells.

**A full collection** clears every mark, traces the whole heap, and frees every
cell it does not reach. What it reaches is old afterwards. Empty pages return to
the pool and the empty regions the next allocation window cannot
reach are unmapped (all of them after `gc()`, an emergency or an idle collection).

The program thread does the collection. A collection runs from start to end
before that thread continues.

A request for a young collection runs a full one instead when the `gc_malloc`
sweep is due, when write barriers are off, when `PERRY_GEN_GC=0` is set, or when
`PHEAP_NO_YOUNG` is set.

The space allocated between young collections follows what the last collections
found alive and how much the heap holds, and is never below one region.
<!-- gc-symbol: trace3_window_bytes in crates/perry-runtime/src/pheap/mod.rs -->

## When a collection can run {#when}

Assume that **any call that can allocate can collect**, including every call
that can run user code (getters, proxies, callbacks, `toString`).

A collection can start:

- at an allocation, when a trigger is due (`gc_check_trigger`);
  <!-- gc-symbol: gc_check_trigger in crates/perry-runtime/src/gc/policy.rs -->
- at an allocation of memory outside the heap (typed array and `Buffer` bytes,
  parsed JSON, native handles). Work owed for such memory runs at the next
  allocation; it is requested every 16 MiB;
  <!-- gc-fact: GC_EXTERNAL_SIDE_ALLOC_STEP = 16 * 1024 * 1024 in crates/perry-runtime/src/gc/policy/external_side.rs -->
- at `gc()`, which runs a full collection;
- at event-loop and microtask boundaries, and when the event loop is about to
  sleep (`gc/idle_reclaim.rs`);
- on host memory pressure (`js_gc_memory_pressure`).

It does not run inside an allocation or an unsafe zone (`GC_UNSAFE_ZONES`).
Inside a `GcSuppressScope` a due collection is owed and runs when the outermost
scope ends.

**No collection runs inside a lifecycle hook** (`async_hooks.createHook`, `v8.promiseHooks`). The
runtime emits a hook from the middle of its own work, so the hook runs in a `HookWindow`
(`gc/policy/hook_window.rs`). A request made inside it, `gc()` included, is owed to the next
allocation or safepoint after the hook. What one hook call allocates therefore stays until that
call returns.

## What keeps an object alive {#roots}

An object is alive when the trace reaches it from a root or, in a young
collection, when it is old.

### The stack, on native targets {#roots-by-target}

On arm64 and x86-64 Apple platforms, Linux, Android, OpenHarmony and Windows,
the collector reads the thread's stack and callee-saved registers
(`crates/perry-runtime/src/pheap/scan.rs`). Compiled code keeps no record of its
live values. On Linux with glibc the scan of the process's own stack ends where the kernel
entered the process: the arguments and the environment above that address are not read.
<!-- gc-symbol: for_each_word in crates/perry-runtime/src/pheap/scan.rs -->

A word keeps a cell alive when it is:

- a boxed pointer, string or BigInt value that names the cell;
- an address inside the cell, or the address just past its end;
- the biased receiver form of the cell's address.

For a `gc_malloc` object the word must name the start: an interior address does
not count. An address stored in any other encoding (shifted, offset, packed with
other bits) is not recognized.

The scan cannot tell an address from a number with the same bits, so an object
can live longer than strictly needed.

### The shadow stack, on other targets {#shadow-stack}

On wasm and 32-bit targets, compiled code publishes its references in shadow frames. See the
[rooting invariant](gc-rooting-invariant.md). For 32-bit watchOS (`arm64_32`)
the compiler refuses to emit code. The target decides; no setting changes it.

### Everything else needs an explicit root {#explicit-roots}

Neither mechanism looks into Rust heap memory. A reference that is only in a
`Vec`, a `Box`, a `HashMap`, a thread-local or a static does **not** keep its
object alive.

| where the reference is | what to use |
|---|---|
| a list of values in a runtime helper | `HeldValues`, `RootedValues`, or a `RootedSlice` of handles |
| a value in a local of a runtime helper | nothing on native targets; a `RuntimeHandle` where the code also runs on wasm |
| a cache or table that outlives the call | a scanner registered with `gc_register_mutable_root_scanner` |
| a global cell of compiled code | `js_gc_register_global_root` |
| a field of a GC object | the object's layout, plus the [write barrier](#barriers-and-weak-references) |

<!-- gc-symbol: RuntimeHandle in crates/perry-runtime/src/gc/roots/runtime_handles/scoped_native.rs -->
<!-- gc-symbol: RootedSlice in crates/perry-runtime/src/gc/roots/runtime_handles/scoped_native.rs -->
<!-- gc-symbol: HeldValues in crates/perry-runtime/src/gc/roots/held_values.rs -->
<!-- gc-symbol: RootedValues in crates/perry-runtime/src/gc/roots/rooted_values.rs -->
<!-- gc-symbol: gc_register_mutable_root_scanner in crates/perry-runtime/src/gc/roots.rs -->
<!-- gc-symbol: js_gc_register_global_root in crates/perry-runtime/src/gc/roots.rs -->

A scanner visits its slots in young collections too, so it must cover every slot
that can hold a young object. `scripts/check/gc_runtime_root_holders.py` keeps
the inventory of runtime holders.

Fields of heap objects are traced exactly, from the object's type and layout,
not by guessing.

## Barriers and weak references {#barriers-and-weak-references}

A young collection does not look inside old objects, except those on the
**remembered list** (`pheap/remset.rs`). A store of a reference to a young
object into an old object or a `gc_malloc` object puts the parent on the list;
for a large object the written page is recorded too. Without that record the
young object can be freed while the parent still points to it.
<!-- gc-symbol: remember in crates/perry-runtime/src/pheap/remset.rs -->

Compiled code emits the barrier with its stores. Runtime code stores through the
helpers in `crates/perry-runtime/src/gc/barrier_store.rs`
(`runtime_store_jsvalue_slot`, `runtime_write_barrier_slot`). An object can be
born old, so use them for initializing stores too unless the parent is known to
be young.
<!-- gc-symbol: runtime_store_jsvalue_slot in crates/perry-runtime/src/gc/barrier_store.rs -->
<!-- gc-symbol: runtime_write_barrier_slot in crates/perry-runtime/src/gc/barrier_store.rs -->

`WeakRef`, `WeakMap`, `WeakSet` and `FinalizationRegistry` targets are not strong
references. Weak processing runs after the trace
(`crates/perry-runtime/src/weakref.rs`). A dead cell of a kind with a finalize
hook has the hook run by the collection that frees it.

The value of a `WeakMap` entry is alive only while its key is; see [WeakMap and
WeakSet storage](weak-collections.md).

With the `external-gc` feature the host's collector does this work: it follows
the object edges to the weak storage, reaches the same fixed point, clears dead
entries in place, and a live registry queues its cleanup for the microtask pump.

## Controls {#controls}

| variable | effect |
|---|---|
| `PERRY_GC_HEAP_LIMIT=N` | heap budget in MiB; a small value makes collections frequent |
| `PERRY_GEN_GC=0` | every collection is full |
| `PERRY_WRITE_BARRIERS=0` | at compile and run time: no barriers, every collection is full |
| `PERRY_GC_IDLE_RECLAIM=0` | no collection when the event loop goes idle |
| `PERRY_GC_DIAG=1` | human-readable collector diagnostics |
| `PERRY_GC_TRACE=1` | structured per-cycle records |
| `PERRY_ALLOC_SITE_SAMPLE=N` | samples which code allocates, every N bytes (`1`: the default interval) |
| `PHEAP_NO_YOUNG=1` | no young collections |
| `PHEAP_YOUNG=N` | young window of N regions |

The rest is in [Environment variables for work on
Perry](../contributing/environment-variables.md).

`scripts/check/check_gc_env_knobs.py` rejects a document, script or workflow
that names a `PERRY_GC_*` variable which nothing reads.

## Testing {#testing}

[Finding a rooting bug](gc-rooting-checks.md#instruments) describes the switches that make a fault
visible. The commands are:

```bash
# compiled programs under both checkers, plus the sabotage rows
scripts/gc/pheap_gate.sh target/release/perry
# the GC programs under each arm of the matrix
python3 scripts/gc/gc_repsel_matrix.py --perry target/release/perry --arms pr
# runtime unit tests
RUST_TEST_THREADS=1 cargo test -p perry-runtime --lib
# the documentation gates
python3 scripts/check/check_gc_env_knobs.py
python3 scripts/check/check_gc_doc_claims.py
```

The `gc-stress` job of `test.yml` runs the matrix and is part of `pr-gate`. The
suites of `gc.yml` run on a schedule, and on a pull request with the
`run-extended-tests` label; they do not block a merge.
