# The GC rooting invariant

Read this before you emit a call from a lowering, or keep a heap reference in
runtime code.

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
- `js_gc_loop_safepoint`, the loop poll of shadow-frame targets;
- `js_gc_collect`, a JavaScript `gc()`.

Treat every call as a collection point unless you have read the runtime source
and found otherwise.

## What is a root

| where the reference is | native targets | wasm and other shadow-frame targets |
|---|---|---|
| register or stack slot of compiled code | found by the stack scan | only through a shadow slot |
| local of a runtime function | found by the stack scan | not seen: use a handle |
| Rust heap, thread-local, static | **not seen**: handle or registered scanner | the same |
| global cell of compiled code | `js_gc_register_global_root` | the same |
| field of a GC object | traced from the object; stores need the write barrier | the same |

Native targets here are arm64 and x86-64 Apple platforms, Linux and x86-64
Windows. The other targets are wasm, Android, OpenHarmony, ARM64 Windows and
32-bit targets.

## Runtime code

- **A container of values is not a root.** A `Vec<f64>` filled across calls that
  allocate loses its elements. Use `RootedValues`, or root each value in a
  `RuntimeHandleScope` and read it back through its handle.
- **A cache is a root.** A thread-local or static that holds a heap pointer needs
  a scanner registered with `gc_register_mutable_root_scanner`, in the same
  change that adds the cache. An unregistered cache fails every time once a
  collection has run after it was filled.
- **A value in a local of shared runtime code needs a handle** when it lives
  across a collection point, because the same code runs on targets without the
  stack scan.
- **Do not encode an address** (shift, offset, packed bits) and keep only the
  encoded form across a collection point.
- **A handle scope truncates on drop.** Do not push onto an outer `RootedValues`
  while an inner `RuntimeHandleScope` is open.
- **A store into an object needs the barrier.** See
  [below](#the-mirror-image-a-missing-write-barrier).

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
| root decision from an inferred type | a local typed `Null` or `Number` gets no slot but holds a heap value | decide roots from the initializer, and fail closed |

## The failure

A missed root frees a live object. Its cell is given to a later allocation, so
the stale reference reads a valid, unrelated object and the program fails later
and elsewhere, typically as `TypeError: value is not a function` or a SIGSEGV.

To make it fail at once, run under `PHEAP_POISON=1`: a freed cell is overwritten
or made inaccessible and never handed out again. Add `PHEAP_VERIFY=1` to check
that every reference the trace reaches names an allocated cell. Make collections
frequent with `PERRY_GC_HEAP_LIMIT=8 PHEAP_YOUNG=1`, and check with
`PHEAP_EXIT_REPORT=1` that they happened. No runtime check can see a value that
was not yet used again when the program ended.

## The static checker

`scripts/gc/gc_root_dominance_check.py` reads emitted LLVM IR of a
shadow-frame build. It reports every collection point that can run between the
instruction that produces a GC value and the root store that publishes it. An
unknown call counts as collecting.

```bash
cargo build --release --features target-wasi -p perry \
  -p perry-runtime-static -p perry-stdlib-static
./scripts/gc/gc_root_dominance_corpus.sh ir-corpus
python3 scripts/gc/gc_root_dominance_check.py ir-corpus --moving-only \
  --allowlist scripts/gc/gc_root_dominance_allowlist.json -v
```

| mode | finds |
|---|---|
| default | a root store that does not dominate a collection point |
| `--unrooted-allocas` | a value that lives in a plain `alloca` and never gets a root store |
| `--stale-registers` | a value read from a root and held in a register across a collection point |

`--moving-only` keeps the findings whose window holds a loop poll or a runtime
helper that can run user code.

It does not see runtime tables and caches, locals in runtime Rust, symbols
missing from its symbol sets, or a slot the object's layout tells the collector
to skip. A clean report says nothing about those.

### The symbol sets

`POLL_CAPABLE_RUNTIME` and `ALLOC_RE` match exact emitted symbol names. A name
codegen does not emit matches nothing and looks like coverage. When you add a
runtime helper that allocates or can run user code, add it in the same change,
and confirm the name against emitted IR:

```bash
grep -ho 'call [^@]*@js_[A-Za-z0-9_.$]*(' ir-corpus/*.ll \
  | sed -E 's/.*@([A-Za-z0-9_.$]+)\($/\1/' | sort | uniq -c | sort -rn
```

`--audit-alloc-re`, `--audit-poll-capable` and `--audit-poll-reach` check the
sets against the runtime's symbols. Nothing checks for a helper that none of
them can name.

## The mirror image: a missing write barrier {#the-mirror-image-a-missing-write-barrier}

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

## The corpora and the CI gate

A hand-written program uses few of the shapes that hold rooting hazards, so the
checker runs over two corpora:

- `scripts/gc/gc_root_dominance_corpus.sh`: programs under
  `tests/fixtures/programs/` chosen for their lowerings;
- `scripts/gc/gc_root_dominance_dep_corpus.sh`: a real npm dependency (`zod`),
  entered through `tests/fixtures/programs/gc-dep-corpus/main.ts`.

The `gc-root-dominance` job of `.github/workflows/gc.yml` runs both. On a pull
request it runs only with the `run-extended-tests` label. It asserts floors on
the number of files, functions and root stores, so an empty corpus fails, and
`--seeded-violations` plants collection points in the real IR that must all be
reported.

Known violations are listed one by one in
`scripts/gc/gc_root_dominance_allowlist.json`. An entry that matches nothing
fails, an entry suppresses at most its `count`, and an unlisted violation fails.

## Rules of thumb

- Root before you call, not after.
- Keep a value rooted until its last use.
- With two or more operands, root the first before lowering the next.
- Read the IR: `perry compile case.ts --target wasi --trace llvm`.
- When in doubt, root it.

## Payload classes with per-instance descriptors

For a private class, call `native_payload::private_prototype` before allocating the first
instance. The family holds the original prototype in the realm's traced prototype
slots. Reassigning the constructor's writable `prototype` property leaves that root intact.

Each `BirthProperty` holds a runtime handle for its getter or data value.
`alloc_with_descriptors` roots the payload cell across instance allocation.
`define_birth_properties` reads each handle while installing the keys in order. After publication the ordinary property slots trace the values. A fresh
getter belongs to its instance. A shared getter needs a traced owner between births.
Use `require_brand` in methods that require the receiver's native payload.
