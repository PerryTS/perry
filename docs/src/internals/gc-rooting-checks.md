# Finding a rooting bug

How to check the [rooting invariant](gc-rooting-invariant.md): a static checker that finds the cause
in the emitted IR, and runtime instruments that turn a stale pointer into an immediate fault. For
anybody who changes a lowering, or who has a crash that moves around.

Start with the checker on the file you are working on:

```bash
PERRY_GC_MOVING_LOOP_POLLS=1 perry compile mycase.ts -o mycase --trace llvm
python3 scripts/gc/gc_root_dominance_check.py .perry-trace/llvm -v
```

Then run the program with a collection at every candidate safepoint and with freed memory protected:

```bash
PERRY_GC_SCHEDULE_SEED=1 PERRY_GC_SCHEDULE_RATE=1 \
PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_PROTECT_FROMSPACE_DEPTH=800 ./mycase
```

## Which tool sees what

| Fault | Tool |
|---|---|
| Stale register or missing root in emitted code | The static checker. The runtime only sees the consequence, later. |
| A runtime cache without a scanner, or an unrooted local in runtime Rust | The runtime instruments. The checker reads only emitted IR. |
| A slot the collector was told not to visit | `PERRY_GC_PROTECT_FROMSPACE_HOLDERS=1`. The holder is live and its neighbour slots were rewritten. |
| A missing write barrier | An [assertion on the IR](gc-rooting-invariant.md#write-barriers). Nothing else. |

A small program is weak evidence. Libraries spread objects into objects, capture variables in
closures that outlive their frame, and build values field by field; a test written by hand does
little of that. Try a program that uses a real npm package.

## The static checker {#checker}

`scripts/gc/gc_root_dominance_check.py` parses the LLVM IR, computes dominance, and reports each
collection point that can run between the instruction that produces a GC value and the store that
roots it. An unknown call counts as collecting, so a gap in its model gives a false report, not a
missed one.

| Mode | Reports |
|---|---|
| (default) | A root store that does not come before every later collection point |
| `--stale-registers` | A value read out of a root and used after a collection point |
| `--unrooted-allocas` | A heap value that lives in a plain `alloca` and is never rooted |
| `--statepoints` | The same questions on the native lowering, from the `"gc-live"` bundles |

`--moving-only` keeps the windows in which a moving minor can run. A window that contains only
`gc()` disappears with it, because a full collection frees and does not move. Check such code
without the flag.

### Two lowerings, two corpora

Native targets use LLVM statepoints and WASI uses shadow frames, so there are two corpora. Each mode
refuses the other's corpus instead of calling it clean.

```bash
# Native: build perry and the static wrapper crates first.
./scripts/gc/gc_root_dominance_corpus.sh ir-corpus-native --lowering native
python3 scripts/gc/gc_root_dominance_check.py ir-corpus-native --statepoints --moving-only -v

# Shadow frames: build the compiler with --features target-wasi.
./scripts/gc/gc_root_dominance_corpus.sh ir-corpus
python3 scripts/gc/gc_root_dominance_check.py ir-corpus --moving-only \
  --allowlist scripts/gc/gc_root_dominance_allowlist.json -v
```

`scripts/gc/gc_root_dominance_dep_corpus.sh` makes a third one from a real npm dependency. Its entry
point is `tests/fixtures/programs/gc-dep-corpus/main.ts`.

With `--statepoints` a value is a root when it is in the safepoint's `"gc-live"` bundle, and
afterwards only the relocated value is valid. LLVM follows `ptr addrspace(1)` values. It does not
follow a NaN-boxed value in a `double`. The report has two classes:

| Class | Meaning | Fix |
|---|---|---|
| `unrooted` | Nothing in the bundle names the object | Root it |
| `stale` | The object is in the bundle, but a copy of its old address is used afterwards | Derive the value again from the relocated one |

### The checker's own tables

`ALLOC_RE` names the calls whose result is a heap value. `POLL_CAPABLE_RUNTIME` names the helpers
that can re-enter JavaScript, by their **exact emitted symbol**. A name that codegen never emits
covers nothing and looks like coverage. A missing name makes `--moving-only` drop a real fault.

**When you add a runtime helper that can run JavaScript, or that allocates through a path that can,
add it to `POLL_CAPABLE_RUNTIME` in the same commit.** The audits find most omissions, but not a
helper whose name has neither `_alloc`, `_new` nor `_create`:

- `--audit-alloc-re` and `--audit-poll-capable` fail on a name that no exported runtime function
  has. Replace such a name with the real symbol; if you only delete it, the hole stays.
- `--audit-poll-reach` fails when an allocating symbol reaches a listed helper through the runtime's
  call graph and is not listed itself.

The audits run before the corpus is built, so a failed audit means that nothing else was checked.

### In CI

The `gc-root-dominance` suite of `.github/workflows/gc.yml` runs all this on a schedule, and on a
pull request that has the `run-extended-tests` label. It does not block a merge. It has minimum
counts of files, functions and safepoints, so an empty corpus fails, and it plants violations into
the real IR to prove that the checker still reports them.

Known violations go into `scripts/gc/gc_root_dominance_allowlist.json`, one entry each, with an
issue and a reason. An entry that matches nothing fails the build, and an entry covers at most its
`count`. Do not raise a `count` to make a build pass.

## Runtime instruments {#instruments}

All are off by default.

| Variable | Effect |
|---|---|
| `PERRY_GC_SCHEDULE_SEED=<u64>` | Adds minor collections at safepoints chosen by a function of the seed and the thread's safepoint number. A seed that fails is a reproducer. |
| `PERRY_GC_SCHEDULE_RATE=<0..1>` | The share of candidate safepoints that collect (default `0.05`). `1` takes every one. Without a seed it does nothing. |
| `PERRY_GC_SCHEDULE_ALLOC_KB=<n>` | A safepoint is a candidate after this much new nursery memory (default `4`). `0` makes every poll a candidate, and is much slower. |
| `PERRY_GC_PROTECT_FROMSPACE=1` | After a copying minor, poisons the old copies and removes all access to their pages. A stale read faults at once, and the report names the object that lived there. `poison` skips the page protection. |
| `PERRY_GC_PROTECT_FROMSPACE_DEPTH=<n>` | How many retired sets stay protected (default `4`). Use `800`: with the default a stale value usually outlives its set. |
| `PERRY_GC_FROMSPACE_SCAN_ABORT=1` | Scans the heap for references to old copies, and aborts on the first with its holder. |
| `PERRY_GC_PROTECT_OLD_SWEEP=1` | The same for collections that do not move: what a sweep frees is poisoned, protected and never reused. `poison` skips the page protection. |
| `PERRY_GC_BUDGETED_OLD_RECLAIM=1` | Reclaims old objects only in steps between which the program runs. |
| `PERRY_GC_FORCE_EVACUATE=1` | Moves live nursery objects whenever that is allowed. |
| `PERRY_GC_VERIFY_EVACUATION=1` | Panics if a live slot still points to a moved object after the rewrite. |

`scripts/gc/gc_schedule_fuzz.sh <binary> [seed-count]` tries many seeds and prints a command for
each failure. Running one seed many times runs the same schedule many times.

### Reading the result

- **A clean run needs proof that something ran.** The exit line `[gc-schedule] done:` counts the
  safepoints, the loop polls and the collections. With rate `1` the program ends with code 70 when
  it forced or moved nothing. For the page protection, look for
  `[gc-fromspace-protect] retired_set=` under `PERRY_GC_DIAG=1`.
- **Loop polls are chosen at compile time.** A program compiled with `PERRY_GC_MOVING_LOOP_POLLS=0`
  has none, and a loop that only computes then never collects.
- **A fault on a protected page is always a real stale read**, at any depth. A deeper ring can only
  find more. If the static checker disagrees, suspect the checker first.
- **Walk up the stack.** The frame that faults often received the stale value from its caller.
- **A seed repeats exactly only in a program with one thread.** With `perry/thread`, each thread has
  its own count, and the system decides how they interleave.
- **Windows has no page protection here.** `=1` acts as `poison`.
