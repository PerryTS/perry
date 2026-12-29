# Native gate: C and Perry kernels K1-K9

Each kernel exists in C (`kernels.c`) and, where Perry can express it, in TypeScript
(`kernels.ts`). K1, K2, K3 and K5 to K9 also exist in native TypeScript (`native.ts`, a file
that starts with `"use native"`) and in Rust (`kernels.rs`, without checks). All take `<name> <iterations> <seed>` and print
`<name> <iterations> <checksum>`; the runner fails if the two checksums differ.
`run_gate.py` measures instructions retired per op and CPU time per op, and writes
`results.json`. Under `--gate`, both are limits and either one fails the run.

## Fairness rule

C and TypeScript must know the same things at compile time. A comparison where one
compiler sees a constant that the other reads at run time measures the constant, not
the compiler: a sum loop with a loop length Perry knew and C did not ran at 0.18 ns/op
against C's 0.52, and at 0.18 on both sides once both knew it.

- **Run time on both sides:** the iteration count and the seed, both from argv. Every
  kernel's input data or starting state depends on the seed.
- **Compile time on both sides:** sizes, masks and constants that are part of the
  kernel's definition (page size, region size, batch size, CRC polynomial). They are
  literals in both files.
- **Results:** every kernel's result reaches the printed checksum on both sides, so
  neither compiler can drop the work.
- **Same optimisation level and CPU:** C builds with `-O3`, Perry's default level, and
  both target `apple-m1` on Apple silicon (clang's default for the triple, and Perry's).
- **A result faster than C is a benchmark error until explained.** `--gate` fails a
  kernel whose instruction or time ratio is below `1/limit` and says so.

The audit behind the rule found one gap common to every kernel: `kernels.ts` held the
seed as a constant (`const SEED = 12345`) while `kernels.c` read it from a volatile, so
Perry could fold everything derived from it and clang could not. Both read it from argv
now. The table lists what else each kernel's compilers can see.

| Kernel | Inputs (both sides) | Notes |
|---|---|---|
| K1 | keys from an LCG started at the seed; pages are `i & 4095`, sorted by construction | page contents are a fixed pattern on both sides; the keys are not |
| K2 | region filled with `i * 0x85EBCA6B ^ seed` | was the fixed pattern `i & 4095`; now seeded on both sides. C addresses the word by byte offset, as Perry does (see below) |
| K3 | FNV state starts at `offset_basis ^ seed` | was a constant start on both sides; now seeded |
| K4 | 1,024 words `i * 2654435761 ^ seed` | seq_cst load on both sides (`atomic_load_explicit`, `Atomics.load`) |
| K5 | 1 MB row buffer and LCG row choice from the seed | C reads with `memcpy`, TS with little-endian `DataView` reads; both are plain loads on arm64. C never tests its bounds; Perry tests the window of all rows once per call |
| K6 | 16 KB page from the seed; table built at run time on both sides | C uses the CRC32C instruction (`-DFORCE_SOFT_CRC` selects the table). `native.ts` uses it through `crc32c` of `@perryts/native`, and `kernels.rs` through `std::arch`; all three take 8 bytes per instruction. `kernels.ts` has only the table, so its gap is the instruction, not the compiler |
| K7 | column values from the seed | both sides sum a batch in 64 bits: a TypeScript sum of uint32 values is exact, so C uses `uint64_t`. Both vectorize the inner loop |
| K8 | thread id and index. `LOG_RECORDS` and the 8 threads are literals on both sides, `n` comes from argv. Every side works in rounds of at most `LOG_RECORDS` records, starts its 8 threads once per round, and starts the index at 0 in each | C's ring and LSN counter are static globals. In TypeScript they are heap memory: two `SharedArrayBuffer`s in `kernels.ts`, with views made inside each `parallelMap` callback, and two arrays reached through the job object in `native.ts`, read into locals before the loop. The loop counter is 64-bit in C and in `native.ts`. C reserves the LSN with `memory_order_relaxed`; `Atomics.add` is `seq_cst` |
| K9 | keys from an LCG started at the seed | page pool and tree state are heap data on both sides. In C, page stores may alias the `tree_root` and `tree_next_page` globals; in TS they live in a separate `Uint32Array`. Neither compiler is told they are distinct |

**K2's C loop.** Perry measured 0.25x of C's instructions and 0.31x of its time on K2 while the
C kernel read `u[i & 0xfffff]`. The compilers knew the same things; LLVM treats the two
address forms differently. The vectorizer reads a masked index as consecutive lanes when the
mask is applied to a byte offset (`(i & mask) << 2`, how Perry addresses every typed-array
element). For an element index it instead guards the vector loop with `n <= 2^20`, the range
in which the mask never wraps, and at the gate's counts the guard always fails, so C ran its
scalar loop. Apple clang 21 and clang 23 behave alike, at `-O2` and `-O3`, with 32-bit and
64-bit counters. The C kernel now uses the byte offset, and both sides run the same 4-lane loop at
1.5 instructions per op.

The C side runs more iterations than the TypeScript side for kernels it finishes
quickly (`C_SCALE` in `run_gate.py`). The count is read at run time on both sides, so
this changes how long each run lasts, not what either compiler knows.

## Usage

```sh
PERRY_BIN=target/release/perry python3 benchmarks/gates/native-gate/run_gate.py            # measure all, write results.json
python3 benchmarks/gates/native-gate/run_gate.py --kernels k2_seq_u32,k9_btree               # a subset
python3 benchmarks/gates/native-gate/run_gate.py --gate                                      # exit 1 on any limit
python3 benchmarks/gates/native-gate/run_gate.py --gate --max-ratio 1.10 --max-time-ratio 1.25
python3 benchmarks/gates/native-gate/run_gate.py --perry-label "release build at <sha>"     # name the build in results.json
python3 benchmarks/gates/native-gate/run_gate.py --self-test                                  # each limit must fail on its own
```

Build the Perry side first (`cargo build --profile perry-dev -p perry -p perry-runtime-static -p perry-stdlib-static`
and `scripts/gc_call_effects/sidecars.sh target/perry-dev`, as AGENTS.md says). The runner pins
`PERRY_RUNTIME_DIR` to the directory holding `perry`. C is built with
Homebrew's `llvm@23` clang (the LLVM Perry links), then `llvm@22`, with `-O3 -pthread`, else `cc`.
`--perry-label` records which build was measured; give it a name, not a path.

## Method

Each implementation runs at `n` and `2n` iterations; the per-op figure is the difference
divided by `n`, so process startup and setup cancel.

- **Instructions** come from `/usr/bin/time -l` (one run per count). Linux uses
  `perf stat -e instructions`; that path is not exercised yet.
- **Time** is the child's user + system CPU time (`RUSAGE_CHILDREN`), the best of 15 runs per
  count. The C and Perry runs are interleaved: each round runs every side at both
  counts, in an order rotated each round, so a burst of load from other processes lands
  on both sides. CPU time does not charge the time a process waits for a core, which
  wall time does on a shared machine. The best wall time is recorded beside it.
- **Machine load** (the 1, 5 and 15 minute load averages) is recorded at the start and
  end of the run and before and after each kernel, with the logical CPU count.

Limits: instruction ratio 1.10 (`--max-ratio`), time ratio 1.25 (`--max-time-ratio`).
Ratios are Perry over C. The time limit is wider because time is noisier: in eight
self-test runs at 1-minute load averages from 27 to 74 on 10 CPUs, identical builds
measured between 0.977x and 1.047x of each other. With best of 9 instead of 15, CPU
time fell to 0.73x in one run of three, and best-of-9 wall time to 0.75x and 0.78x in
two of three. Perry's start-up
varies by about 20 million instructions from run to run, so each TypeScript iteration
count gives a difference of at least about 400 million instructions.

`--self-test` builds a C-only kernel three ways and runs them through the same
measurement and the same gate function. The loop is a dependent chain of loads, so it is
bound by load latency:

| Case | Reference | Candidate | Must trip |
|---|---|---|---|
| identical builds | 16 KB span | the same binary | nothing |
| same instructions, slower | 16 KB span (L1) | 256 KB span (L2) | the time limit only |
| more instructions, same time | 256 KB span | 256 KB span plus independent ALU work | the instruction limit only |
| faster than the reference | 256 KB span | 16 KB span | the faster-than-C check only |

The span is read from a volatile, so the span builds compile to the same loop. The
self-test passes only if each case trips exactly the checks listed.

## Native TypeScript (Apple M1, macOS, LLVM 23.1.8 for C and Perry)

Time per op, and the ratio of native TypeScript to C and to Rust. The 1-minute load average
was 7.1 at the start and 2.4 at the end, on 8 logical CPUs. The gate holds native
TypeScript to the same limits against both.

| Kernel | C ns/op | Rust ns/op | native ns/op | to C | to Rust |
|---|---|---|---|---|---|
| K1 page binary search | 24.37 | 24.35 | 24.39 | 1.00x | 1.00x |
| K2 sequential u32 read | 0.16 | 0.16 | 0.16 | 1.00x | 1.00x |
| K3 64-bit FNV step | 1.25 | 1.25 | 1.25 | 1.00x | 1.00x |
| K5 row field read by offset | 1.03 | 1.03 | 1.03 | 1.00x | 1.00x |
| K6 CRC-32C of a 16 KB page | 1,919.81 | 1,919.14 | 1,918.71 | 1.00x | 1.00x |
| K7 filter and sum, 1,024-row batches | 80.82 | 80.51 | 80.48 | 1.00x | 1.00x |
| K9 B+ tree insert and lookup | 254.24 | 262.40 | 258.55 | 1.02x | 0.99x |

K6 and K7 come from a later run than the other rows, the median of three; the 1-minute load average
was between 1.4 and 1.8. An M1 finishes one CRC-32C instruction every 3 cycles when each needs the
result of the one before, which is the time of K6 on every side. The instruction counts differ: 6
per 8 bytes in C, where clang shifts the index before it compares it, and 5 in Rust and native
TypeScript. K6 in regular TypeScript, a table, takes 40,929 ns (21.3x).

### K6 and K7 on x86-64 (EPYC 7443P, Linux, LLVM 23.1.8 for C and Perry)

All sides are built for `x86-64-v3`, Perry's default. CPU time per op, best of 11 interleaved runs
per count; the runner's instruction counts need `perf`, which this machine does not have.

| Kernel | C ns/op | Rust ns/op | native ns/op | to C | to Rust |
|---|---|---|---|---|---|
| K6 CRC-32C of a 16 KB page | 2,165.3 | 2,169.0 | 2,171.3 | 1.00x | 1.00x |
| K7 filter and sum, 1,024-row batches | 158.3 | 159.0 | 163.9 | 1.04x | 1.03x |

The loop over a page has the same instructions in C and in native TypeScript. So has the loop over
the rows of a batch in K7. What is left in K7 is the total of all batches: it is a `number` in
TypeScript, so each batch is added as a double, and a `uint64_t` in C. C with the table
(`-DFORCE_SOFT_CRC`) takes 46,147 ns for K6 (21.4x).

### K8 on eight threads (Apple M1, macOS, LLVM 23.1.8 for C and Perry)

K8 is measured apart from the table above because its time is the cost of eight threads
passing one cache line around, not of the loop. CPU time per record summed over the 8 threads,
4,000,000 records, three runs of `run_gate.py --kernels k8_log_append`; the 1-minute load
average was 1.3 before the first run and 6.1 after the last, on 8 logical CPUs, with K8 itself
the only load:

| Side | ns/op, three runs | to C |
|---|---|---|
| C | 380.5, 381.7, 382.3 | |
| Rust | 399.0, 394.9, 398.3 | 1.03x to 1.05x |
| native TypeScript | 369.8, 349.7, 381.9 | 0.92x to 1.00x |
| regular TypeScript (`parallelMap`, runtime built with the dev profile) | 414.1, 418.5, 634.6 | 1.09x to 1.66x |

Native TypeScript is below C in two of the three runs. That is the spread of this kernel and
not a faster loop: the loops have the same ten instructions (see the fairness table). Six
programs timed in one interleaved session, 15 rounds each, gave per-round figures from 314 to
448 ns/op, and four builds of the C kernel alone differ as much as C and native TypeScript do:

| Program | best of 15 | median of the rounds | lowest and highest round |
|---|---|---|---|
| C as in `kernels.c` (relaxed fetch-add, static ring and counter) | 343.9 | 363.5 | 323.5 to 394.5 |
| C with a `seq_cst` fetch-add | 324.8 | 344.7 | 315.3 to 385.9 |
| C with ring and counter on the heap, relaxed | 352.3 | 389.3 | 330.8 to 417.7 |
| C with ring and counter on the heap, `seq_cst` | 347.1 | 375.2 | 314.3 to 427.4 |
| native TypeScript | 318.8 | 352.8 | 318.8 to 360.4 |
| Rust | 360.6 | 378.0 | 339.1 to 447.7 |

So neither the ordering of the fetch-add (`ldadd` against `ldaddal`) nor where the ring and
the counter live shows above the noise, and `kernels.c` keeps its relaxed fetch-add.

K8's instruction counts are not a measure of the loop either: the count of a process includes
what the system does for its threads, and the same C binary gave between 10.9 and 15.4
instructions per record. The three runs gave C 15.1 to 15.4, Rust 15.9 to 16.1, native
TypeScript 6.2 to 6.7 and regular TypeScript 377 to 378. The gate's instruction limit says
nothing for this kernel; compare the loops by their disassembly instead.

## Results (Apple M1 Max, macOS 27.2, Homebrew clang 22.1.8, installed Perry 0.5.1663)

Recorded in `results.json` by `run_gate.py --gate --perry-label "installed perry 0.5.1663"`.
The 1-minute load average was 65 at the start and 71 at the end, on 10 logical CPUs. Every
kernel with a Perry version fails both limits; this is the baseline, not a CI gate.

| Kernel | C instr/op | C ns/op | Perry instr/op | Perry ns/op | instr ratio | time ratio |
|---|---|---|---|---|---|---|
| K1 page binary search, private | 118.3 | 40.48 | 275.8 | 130.91 | 2.33x | 3.23x |
| K1 page binary search, shared memory | 118.9 | 47.46 | 2,546.0 | 546.88 | 21.40x | 11.52x |
| K2 sequential u32 read | 6.0 | 0.63 | 9.1 | 7.11 | 1.52x | 11.32x |
| K3 64-bit FNV step | 6.0 | 1.33 | 4,405.8 | 283.28 | 733.94x | 213.52x |
| K4 atomic load | 4.0 | 0.58 | 1,182.1 | 66.80 | 295.77x | 115.12x |
| K5 row field read by offset | 7.5 | 1.07 | 34.2 | 7.98 | 4.56x | 7.49x |
| K6 CRC-32C of a 16 KB page | 12,319.0 | 2,048.00 | 133,878.1 | 45,584.50 | 10.87x | 22.26x |
| K7 filter and sum, 1,024-row batches | 1,041.1 | 66.74 | 8,246.3 | 1,699.07 | 7.92x | 25.46x |
| K8 log append, 8 threads | 20.9 | 68.97 | unsupported | unsupported | | |
| K9 B+ tree insert and lookup | 1,578.2 | 296.06 | 46,308.7 | 3,990.02 | 29.34x | 13.48x |

K2 and K3 above were recorded with the earlier C loop of K2 and lower counts. On main at
79c14eed0, Apple M1, with both sides built by LLVM 23.1.8, the current kernels give K2 1.5 against
1.5 instructions and 0.16 against 0.16 ns (1.00x both), and K3 6.0 against 6.0 instructions and
1.25 against 1.25 ns (1.00x both).

K7 and K9 above were recorded before column loops ran in call-free regions. On Apple M1, with both
sides built by LLVM 23.1.8 and K7 at 400,000 batches (K7's C sum was still 32-bit in its first row):

| Kernel | C instr/op | C ns/op | Perry instr/op | Perry ns/op | instr ratio | time ratio |
|---|---|---|---|---|---|---|
| K7, main before, 32-bit C sum | 1,040.9 | 60.02 | 8,232.8 | 1,534.60 | 7.91x | 25.57x |
| K7 | 1,305.1 | 80.74 | 1,305.1 | 80.84 | 1.00x | 1.00x |
| K9, main before | 1,569.7 | 253.53 | 47,360.3 | 3,029.57 | 30.17x | 11.95x |
| K9 | 1,569.8 | 253.86 | 2,180.4 | 329.10 | 1.39x | 1.30x |

K7 is inside the gate and K9 is not. K7's C kernel used to add a row in a `uint32_t`, which
wraps, while the TypeScript sum is exact, so Perry added it in 64-bit lanes and did more work
than C: with `uint32_t acc` C takes 1,040.5 instructions and 60.70 ns in the same session (1.23x
and 1.33x). Both sums are 64-bit now. The values are below 4,096, so a batch never wrapped and
the checksums are the same. In K9 what remains is on the chain of loads from one page to the
next: page offsets such as `p * PAGE_WORDS` are Numbers and are converted to an integer at each
access.

K5 above was recorded before a DataView could be a receiver of a call-free region. On a loaded Apple
M1, with both sides built by LLVM 23.1.4 and both builds interleaved in one run at 100,000,000 rows:

| Kernel | C instr/op | C ns/op | Perry instr/op | Perry ns/op | instr ratio | time ratio |
|---|---|---|---|---|---|---|
| K5, main before | 7.5 | 1.12 | 32.0 | 1.42 | 4.25x | 1.27x |
| K5 | 7.5 | 1.11 | 7.5 | 1.11 | 1.00x | 0.99x |

Of the 32 instructions, 13 tested or carried the state of the hoisted receiver proof, 5 compared
the two offsets with the view's length, 2 polled for a collection and 3 stepped two counters. The
region tests all of that once at its entry, and its loop is the one clang emits.

No kernel is faster than C. Iteration counts are in `results.json`. K8's time is CPU
time summed over its 8 threads (its best wall time is 19.5 ns/op).

### Caveats

- **Perry build.** These numbers use the installed `perry` 0.5.1663, not a build of
  this tree. Set `PERRY_BIN` and `--perry-label` to measure another build.
- **Instructions and time disagree.** K2 runs 1.5x the instructions of C and takes
  about 11x the time; that is why time is a limit of its own.
- **K8 is "unsupported" in the table above** because it was recorded with the installed
  0.5.1663, where `Atomics.add` was not atomic across `parallelMap` threads. On current
  main 8 x 1,000,000 reservations hand out every index once, and K8 exists in `kernels.ts`
  and `native.ts`. `parallelMap` starts one thread for each of the 8 elements on a machine
  with 8 or more cores, and fewer on a smaller one.
- **Noise.** One run per count for instructions. On a loaded machine the count also
  includes work that grows with run time (a few percent at tens of ns per op), which is
  why the self-test keeps its loops short.
- **K8 is not stable.** Its eight threads contend for one counter, and its C figures
  moved between 21 and 39 instructions per op across three recordings on this machine.
- **No numbers are estimated.** Each row comes from one `run_gate.py` run.
- **Iteration limits.** K8 needs a multiple of 8. K9's page pool holds
  8,192 pages; the sizes above use a few hundred.
