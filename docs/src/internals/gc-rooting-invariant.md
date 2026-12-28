# The GC rooting invariant

The rule that every value the garbage collector manages must obey, in the code that the compiler
emits and in the runtime's Rust. Read this before you emit a call from a lowering, keep a heap
pointer across an allocation, or add a store to a heap slot.

[Finding a rooting bug](gc-rooting-checks.md) describes the static checker and the runtime
instruments.

## The rule

> **A GC-managed value that is live across a collection point must be reachable from a root
> before that point.**
>
> A value read out of a root and held in a register or a Rust local across a call is **not**
> rooted. It is a copy, and the collector cannot see copies.

The collector moves objects. An evacuating minor walks the roots, copies the live objects and
rewrites every reference it can reach. A reference it cannot reach keeps the old address, and that
memory is reused at once.

A collection point is any of these:

- an allocation: `js_object_alloc`, `js_array_alloc`, `js_closure_alloc`, a string concatenation,
  boxing;
- a call that can allocate, which is almost every runtime helper. `js_object_set_field_by_name`
  allocates for the keys-array transition. A property read can run a getter, which is user code;
- `js_gc_loop_safepoint`, the poll on a loop's back edge;
- `js_gc_collect`, the `gc()` of JavaScript. It marks from precise roots, so a value that is not
  reachable from one is freed.

Assume that **a call collects unless you have read the runtime source and proved otherwise**.

## What a violation looks like

- The symptom appears cycles later and somewhere else: `TypeError: value is not a function`, or a
  segmentation fault where the stale pointer is finally used.
- No probe can see it at the moment of the collection, because there is nothing for the collector to
  find.
- It shows only where a collection can happen. A loop gets a poll only when
  `loop_purity::loop_may_allocate` says that it can allocate.

## The ways it breaks

**The slot is outside the frame.** `js_shadow_slot_bind` checks the index against the frame size and
silently returns when it is too large. The IR says that the value is rooted, and it is not. Look for
a `js_shadow_slot_bind(i32 N, …)` with `N` at or above the frame size.

**The root store comes after a call that collects.** Between the allocation and the store the value
lives only in a register. The slot then holds an address that is rooted and dangling:

```llvm
%obj = call ptr @js_object_alloc(i32 4)
%ret = call double @js_call_function(double %a)   ; can move %obj
store ptr %obj, ptr %slot                          ; stores the old address
```

**An operand is held while the next one is evaluated.** The receiver of a method call is loaded, and
then the arguments are lowered. The base of `base[key]` is loaded, and then the key. Each later
operand can allocate. Read the root again after every collection point.

**A cache in the runtime holds a pointer.** A `static` or thread-local cell with a heap pointer is a
root. Without a registered scanner it is stale from the first moving collection on, so the test
fails every time and not now and then. Register the cell with `gc_register_mutable_root_scanner` in
the same commit. The static checker reads emitted IR and cannot see this case.

**The root decision trusted a type.** A local whose declared or inferred type is `null` or `number`
can hold an object. The pointer collector (`collectors/pointer_locals.rs`) must answer "pointer" for
anything it cannot classify. See [Local binding type evidence](local-binding-type-evidence.md).

**A store told the collector the wrong old value.** A store helper that takes the old bits of a slot
must read them from inside the range that the collector walks. Uninitialized bytes that look like a
pointer make the first store seem an overwrite of pointer with pointer. That skips the slot-mask
update, and the slot is never visited.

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

## Roots that are read again from a global

A root slot whose only heap value is a copy of an immutable global is not relocated. It is read
again from that global at each use (`crates/perry-codegen/src/function/precise_roots/remat.rs`).

- Two families of globals qualify: string-literal handles (`<mod>_.str.N.handle`) and class-keys
  arrays (`@perry_class_keys_*`). Both are registered with `js_gc_register_global_root`, are
  rewritten when their object moves, and are written only by their module's initializer.
- The pass checks the rest on the emitted IR: every store into the slot loads that one global or a
  constant, the slot's address does not escape, and the function does not store to the global. A
  slot that fails a check stays an ordinary `ptr addrspace(1)` root.
- The slot records "holds the global's value" as a marker in the `0x7FFC` band. Each read is
  `select(slot == marker, load @G, slot)`, so a consumer sees a value loaded after the last
  safepoint.
- Module variables (`@perry_global_*`) and static fields are registered roots too, but the program
  assigns them again, so they never take this path: a second read could see a later value.

## The write barrier is the mirror image {#write-barriers}

Rooting is about a value the collector cannot **find**. The write barrier is about an edge the
collector is not **told about**: an old object that points to a young one. A store without its
barrier writes the right bits, and the program goes on. The remembered set is only incomplete.

No run can prove that a barrier is there. The fault shows only when all of this happens: the parent
is old before the store, the child is still young at the next minor, that collection is a minor and
not a full one, and nothing else leads to the child. The knobs that look like evidence test
something else:

- `PERRY_GC_FORCE_EVACUATE` and `PERRY_GC_VERIFY_EVACUATION` check that references to moved objects
  were rewritten, not that an edge was remembered.
- `PERRY_GEN_GC=0` never reads the remembered set, so the fault cannot happen.
- `PERRY_GC_SCHEDULE_RATE=1` with `PERRY_GC_PROTECT_FROMSPACE` catches a stale pointer to a moved
  object.

So a change that adds or moves a store on a GC slot needs an **assertion on the emitted IR**:

1. The arm that can store a pointer has the write barrier, the layout note and the string reference
   count.
2. That arm is reached: assert the `br i1` into the block, not only that the block exists.
3. The arm that cannot store a pointer has none of the three.
4. Delete each element in turn and see the test fail.

Put it in a `#[cfg(test)]` module under `src/`. A pull request does not run `crates/*/tests/` unless
it names the suite. `crates/perry-codegen/src/expr/class_field_barrier_tests.rs` is an example.

### `GC_STORE_AUDIT`

Every raw store to a GC slot has a comment with its verdict: `BARRIERED`, `EXTERNAL_BARRIERED`,
`ROOT`, `INIT`, `POINTER_FREE` or `STACK`.

```rust
// GC_STORE_AUDIT(BARRIERED): the slot write is unconditional; the barrier
// below is guarded only by a live test that the stored bits carry no heap
// pointer, which is the barrier's own first test.
```

`scripts/check/gc_store_site_inventory.py`, part of `lint`, fails on a store without one. It also
checks the claim for two of the classes:

- `BARRIERED` in `perry-codegen`: the call to the barrier emitter must have a literal stem that is
  in `VERIFIED_BARRIER_STEMS` (`crates/perry-codegen/src/expr/barrier_stem_census_tests.rs`). The
  test there compiles a probe for each stem and follows the branch to the barrier call.
- `BARRIERED` and `EXTERNAL_BARRIERED` in the runtime and the standard library: between the marker
  and the end of the function there must be a call to a barrier primitive, or to a helper that
  reaches one. Two stores and one barrier in the same function still pass.

The other four verdicts are checked only by people.

## Rules of thumb

- **Root before you call, not after**, and without a condition. Do not ask whether this call
  collects: a lowering's own helper calls are easy to forget.
- **Read the root again after every collection point.** Do not keep a load across a call.
- **Evaluate one operand, then another: root the first.**
- **When in doubt, root it.** A redundant slot costs one store.
- **Read the IR** with `--trace llvm`, and run the checker on it.
