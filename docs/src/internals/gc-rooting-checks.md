# Finding a rooting bug

How to check the [rooting invariant](gc-rooting-invariant.md): heap checkers that turn a freed object
into an immediate fault, and a static checker for targets with shadow frames. For anybody who changes
a lowering, or who has a crash that moves around.

Run the program with many collections, a check of the heap at each one, and freed memory protected:

```bash
PERRY_GC_HEAP_LIMIT=8 PHEAP_YOUNG=1 PHEAP_VERIFY=1 PHEAP_EXIT_REPORT=1 ./mycase
PHEAP_STRESS=everyalloc PHEAP_POISON=1 ./mycase
```

The second line is the stress run of the tests. `scripts/gc/stress.env` holds its switches; a parity
test asks for it with `// parity-gc: stress`, a test of the `perry` crate with `support/gc_stress.rs`.
It collects at every birth of a small object, so a value that the collector does not see is gone
at the next one. The `[poison]` line at the end counts the collections. The run needs address space
for all memory the program ever used.

`// parity-gc: verify` is the `PHEAP_VERIFY=1` run (`scripts/gc/verify.env`), for tests of the
remembered list: it checks the list itself. A dead parent on the list does no harm that a stress
run would see.

## Which tool sees what

| Fault | Tool |
|---|---|
| A runtime cache without a scanner, or a reference only on the Rust heap | The stress run. The static checker reads only emitted IR. |
| A missing root in compiled code for wasm | The stress run on WASI: `scripts/wasi/wasi_run.py <perry> --suite gc-stress`. |
| A missing handle in a runtime function on wasm | `scripts/gc/wasm_runtime_roots_check.py`, which reads the MIR of the runtime. |
| A missing root in code for a shadow-frame target | The static checker. The runtime only sees the consequence, later. |
| A missing write barrier | The stress run, or `PHEAP_VERIFY=1` for the edges the run produced, and an [assertion on the IR](gc-rooting-invariant.md#write-barriers). |

A small program is weak evidence. Libraries spread objects into objects, capture variables in
closures that outlive their frame, and build values field by field; a test written by hand does
little of that. Try a program that uses a real npm package.

## Runtime instruments {#instruments}

All are off by default.

| Variable | Effect |
|---|---|
| `PHEAP_VERIFY=1` | Checks the heap's invariants at every page refill and every collection; a failure aborts. |
| `PHEAP_POISON=1` | Overwrites or protects freed cells and never reuses them, so a use after free fails at once. |
| `PHEAP_STRESS=everyalloc` | A collection at every birth of a small object, one in 16 a full one. After 10,000 collections at every second birth, after 20,000 at every fourth, and so on. |
| `PHEAP_STRESS=everyslow` | A young collection each time a thread takes a new run of cells. Births that follow each other in one size class pass without one. |
| `PHEAP_EXIT_REPORT=1` | Checks once at thread exit and prints counts, including collections. |
| `PHEAP_YOUNG=N` | Young window of N regions. |
| `PERRY_GC_HEAP_LIMIT=N` | Heap budget in MiB; a small value makes collections frequent. |
| `PHEAP_SABOTAGE=nostack` | The scan reads no stack word: a test of the checkers. |
| `PHEAP_SABOTAGE=remembered` | Old-to-young stores are not remembered: a test of the checkers. |

- **A clean run needs proof that something ran.** It shows something only if collections happened
  while the value in question was live. Read the exit report.
- **A fault on a freed cell is always a real use after free.** If the static checker disagrees,
  suspect the checker first.
- **Walk up the stack.** The frame that faults often received the stale value from its caller.
- No runtime check can see a value that was not used again before the program ended.

`scripts/gc/pheap_gate.sh <perry>` runs programs under both checkers, and the sabotage rows that must
fail. `scripts/gc/gc_repsel_matrix.py` runs the GC programs in each arm of its matrix.

## The static checker {#checker}

`scripts/gc/gc_root_dominance_check.py` reads emitted LLVM IR of a
shadow-frame build. It reports every collection point that can run between the
instruction that produces a GC value and the root store that publishes it. An
unknown call counts as collecting.

No target the compiler emits code for today has shadow frames, so CI runs its
self-tests only.

```bash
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

### The corpora and the CI gate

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
