# The GC rooting invariant

Read this before you emit a call from a lowering, or keep a heap reference in
runtime code. [Finding a rooting bug](gc-rooting-checks.md) describes the static
checker and the runtime instruments.

## The rule

> **A GC object that is used after a collection point must be reachable from a
> root, or from a live object, at that point.**

A collection frees what the trace does not reach. It moves nothing, so an
address stays valid exactly as long as the object stays reachable. The heap,
collections and barriers are described in [Garbage collector](garbage-collector.md).

A **collection point** is any of:

- an allocation;
- a call that can allocate, which includes most runtime helpers;
- a call that can run user code (a getter, a proxy trap, a callback);
- `js_gc_loop_safepoint`, the loop poll of wasm and of shadow-frame targets;
- `js_gc_collect`, a JavaScript `gc()`.

Treat every call as a collection point unless you have read the runtime source
and found otherwise.

## What is a root

| where the reference is | native targets | wasm (WASI) | shadow-frame targets |
|---|---|---|---|
| register or stack slot of compiled code | found by the stack scan | found by the stack scan: the compiler stores what a call needs kept into the linear stack | only through a shadow slot |
| local of a runtime function | found by the stack scan | not seen: use a handle | not seen: use a handle |
| Rust heap, thread-local, static | **not seen**: `HeldValues`, `RootedSlice` or a registered scanner | the same | the same |
| global cell of compiled code | `js_gc_register_global_root` | the same | the same |
| field of a GC object | traced from the object; stores need the write barrier | the same | the same |

On wasm no collection starts inside an allocation, because the locals of a
runtime function are out of the scan's sight. What is due runs at the next point
of compiled code (a loop poll, the refill of its allocation window, the entry of
a function) or before the runtime calls a native function value. A runtime
function must therefore keep a value in a handle only across a call that can run
a function value.

Native targets here are arm64 and x86-64 Apple platforms, Linux, Android,
OpenHarmony and Windows. wasm is both WASI targets, preview 1 and preview 2. The
shadow-frame targets are the other 32-bit ones.

## Runtime code

- **A container of values is not a root.** A `Vec<f64>` filled across calls that
  allocate loses its elements. Use `HeldValues`, or `RootedValues` within one
  handle scope.
- **A container of handles is not a root either.** On native targets a
  `RuntimeHandle` is the value itself, so a handle in a `Vec`, a `Box`, or a
  closure or struct on the Rust heap protects nothing. Collect handles into a
  `RootedSlice`. For tuples and structs, put a copy on one with
  `handle.held(&mut keep)` and let `keep` live as long as the container.
- **A copied listener list needs a root.** Once a list is taken or copied out of
  its registry, a callback can remove a later entry. Hold the copy with
  `PinnedValues` while the callbacks run.
- **A handle roots its value until it is dropped**, whether or not it is read
  again. It must stay in a local, an argument or a struct on the stack.
- **A cache is a root.** A thread-local or static that holds a heap pointer needs
  a scanner registered with `gc_register_mutable_root_scanner`, in the same
  change that adds the cache. An unregistered cache fails every time once a
  collection has run after it was filled.
- **A value in a local of shared runtime code needs a handle** when it lives
  across a collection point, because the same code runs on targets without the
  stack scan.
- **Do not encode an address** (shift, offset, packed bits) and keep only the
  encoded form across a collection point.
- **On wasm a handle scope truncates on drop.** Do not push onto an outer
  `RootedValues` while an inner `RuntimeHandleScope` is open.
- **A store into an object needs the barrier.** See
  [below](#write-barriers).

`scripts/check/gc_runtime_root_holders.py` keeps the inventory of runtime
holders and fails on an unclassified one.

## Codegen on native targets

Compiled code emits no root bookkeeping. The root-set analysis still marks each
local or temporary that may hold a heap reference; on these targets the marks
only give the marked home the type `i64`
(`crates/perry-codegen/src/function/value_homes.rs`).

A lowering must still make sure that a reference it needs later is in a register,
a stack slot, a registered global or a reachable object, as a boxed value or an
address the scan recognizes. A buffer from native `malloc` is none of these.

## Codegen on shadow-frame targets

Only shadow slots, registered globals and reachable objects keep a value alive.
A value read out of a root and held in an SSA register is a copy the collector
cannot see. These are the ways the rule gets broken:

| shape | what goes wrong | what to look for |
|---|---|---|
| slot index past the frame | `js_shadow_slot_bind` with an index `>=` the frame size returns without binding | compare each bind with the frame's size |
| root store after a collecting call | the value is only in a register during the call | the store must come before the call |
| receiver across the argument list | the receiver's slot is overwritten or cleared while arguments are lowered | keep it rooted until the call |
| base across the key expression | lowering the key allocates before the base is rooted | root the first operand before lowering the second |
| root decision from an inferred type | a local typed `Null` or `Number` gets no slot but holds a heap value | decide roots from the initializer, and fail closed: `collectors/pointer_locals.rs` answers "pointer" for what it cannot classify. See [Local binding type evidence](local-binding-type-evidence.md) |

## Rooting by construction, in codegen {#combinators}

Codegen represents an SSA value as a `String`, so the type system does not stop anybody from using
one after a call. The API in `crates/perry-codegen/src/rooting/` closes that gap by never handing
out an unrooted register:

- `call_rooted` emits a call that can collect and roots its result in one step. You get a
  `RootedSlot`, not a register.
- `RootedSlot` has no `read`. `call_with_roots` and `call_void_with_roots` read the slots again as
  part of the call that uses them, so "load early, use late" cannot be written.
- `with_operands_rooted` lowers a list of operands, keeps the earlier ones rooted while the later
  ones are evaluated, and releases the group on every path, `?` included.

`rooting/ledger.rs` lists the modules that use only this API; a test fails when a listed module
names the raw one. New lowering code uses the API, and its module goes into the ledger.

What the API does not do:

- It does not make the mistake a compile error. A lowering can still go around it with
  `ctx.block().call`. The borrow form that would reject this needs an emitter with interior
  mutability, which `FnCtx` does not have. The `compile_fail` doctests in `rooting/mod.rs` prove
  that form, not the code that runs.
- It trusts the table of helpers that do not collect. A wrong entry there hides a window.
- It says nothing about Rust code in the runtime. There, `RuntimeHandleScope` is the tool, and
  nothing forces you to use it.

## The failure

A missed root frees a live object. Its cell is given to a later allocation, so
the stale reference reads a valid, unrelated object and the program fails later
and elsewhere, typically as `TypeError: value is not a function` or a SIGSEGV.

## The mirror image: a missing write barrier {#write-barriers}

The rule above is about a value the collector cannot find. The write barrier is
about an edge the collector is not told about: a young collection does not look
inside an old object that is not on the remembered list.

A missing barrier changes nothing at the store. It shows only when the parent is
already old, the child is still young at a later young collection, and no other
path reaches the child. A program that prints the right output is therefore weak
evidence, and `PERRY_GEN_GC=0` hides the bug entirely, because a full collection
does not use the remembered list. `PHEAP_VERIFY=1` checks, at each collection,
that every old cell holding a reference to a young cell is remembered; it can
only check the edges the run produced.

### What a change that adds or moves a store owes

A **store helper that takes the old bits of a slot** must read them from inside
the range the collector walks. Uninitialized bytes that look like a pointer make
the first store seem an overwrite of pointer with pointer; that skips the
slot-mask update, and the slot is never visited.

A **static IR assertion** for compiled stores:

1. The bookkeeping is present in the pointer-capable arm: write barrier, layout
   note and string reference count.
2. The arm is reached: assert a branch into the block, not only that the block
   exists.
3. The pointer-free arm does not contain the bookkeeping.
4. Delete each element in turn and see the test fail.

Put the test under `src/`, so it runs with the per-PR unit tests.
`crates/perry-codegen/src/expr/class_field_barrier_tests.rs` and
`crates/perry-codegen/src/expr/index_set_barrier_tests.rs` show the shape.

### The `GC_STORE_AUDIT` marker

Every raw store into GC-relevant memory carries a marker with its verdict:
`BARRIERED`, `EXTERNAL_BARRIERED`, `ROOT`, `INIT`, `POINTER_FREE` or `STACK`.
`scripts/check/gc_store_site_inventory.py` fails on a site without one.

It verifies the claim for `BARRIERED` and `EXTERNAL_BARRIERED` only: in
`perry-codegen` against the stem census
(`crates/perry-codegen/src/expr/barrier_stem_census_tests.rs`), and in the
runtime and stdlib by requiring a call to a barrier primitive or a registered
discharge helper later in the same function. The other verdicts are checked by
review alone.

## Rules of thumb

- Root before you call, not after.
- Keep a value rooted until its last use.
- With two or more operands, root the first before lowering the next.
- Read the IR: `perry compile case.ts --target wasi --trace llvm`.
- When in doubt, root it.
