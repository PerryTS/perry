# Native gate: C and Perry kernels K1-K9

Each kernel exists in C (`kernels.c`) and, where Perry can express it, in TypeScript
(`kernels.ts`). Both print `<name> <iterations> <checksum>`, and the runner fails if the
two checksums differ. `run_gate.py` measures instructions retired per op (the blocking
metric) and best-of-9 wall time per op (secondary), and writes `results.json`.

## Usage

```sh
PERRY_BIN=target/release/perry python3 benchmarks/native-gate/run_gate.py            # measure all, write results.json
python3 benchmarks/native-gate/run_gate.py --kernels k2_seq_u32,k9_btree               # a subset
python3 benchmarks/native-gate/run_gate.py --gate --max-ratio 1.10                     # exit 1 if any instruction ratio exceeds the limit
python3 benchmarks/native-gate/run_gate.py --self-test                                  # slowed C must fail; C against itself must pass
```

Build the Perry side first (`cargo build --profile perry-dev -p perry -p perry-runtime-static -p perry-stdlib-static`
and `scripts/gc_call_effects/sidecars.sh target/perry-dev`, as AGENTS.md says). The runner pins
`PERRY_RUNTIME_DIR` to the directory holding `perry`. C is built with
`/opt/homebrew/opt/llvm@22/bin/clang -O2 -pthread` when present, else `cc`.

Method: each implementation runs at `n` and `2n` iterations; the per-op figure is the
difference divided by `n`, so process startup and setup cancel. Instructions come from
`/usr/bin/time -l` (one run per count). Time is the best of 9 process runs per count.
Linux uses `perf stat -e instructions`; that path is not exercised yet.
Checksums are the same for both sides, and the C side is forced to keep its work: every
input depends on a volatile seed and every result is printed.

The kernels are: K1 binary search over 256 sorted 16 KB pages (private `malloc` and
`MAP_SHARED`/`SharedArrayBuffer`); K2 sequential `u32` reads; K3 FNV-1a 64-bit (Perry
uses `BigInt`); K4 seq_cst atomic load (`Atomics.load`); K5 32-byte rows with a 12-byte
header and `u32` fields at offsets 12 and 16; K6 CRC-32C of a 16 KB page, chained, with
hardware instructions on arm64/SSE4.2 and table fallback (`-DFORCE_SOFT_CRC` checks it
matches); K7 filter (`> 2048`) and sum of 1,024-row batches; K8 16-byte log records
appended by 8 threads with a fetch-add LSN into a 16 MB ring; K9 B+ tree with 16 KB
pages, insert then lookup of each key.

## Baseline (Apple M1 Max, macOS 27.2, Homebrew clang 22.1.8, Perry 0.5.1663)

Recorded in `results.json` by `run_gate.py --gate`. The gate fails on 9 of 10 kernels;
this is the baseline, not a CI gate (the gate is not wired into CI).

| Kernel | C instr/op | C ns/op | Perry instr/op | Perry ns/op | instr ratio | time ratio |
|---|---|---|---|---|---|---|
| K1 page binary search, private | 118.0 | 27.86 | 267.8 | 57.37 | 2.27x | 2.06x |
| K1 page binary search, shared memory | 118.1 | 27.57 | 2,520.3 | 360.50 | 21.34x | 13.07x |
| K2 sequential u32 read | 6.0 | 0.51 | 9.0 | 6.00 | 1.49x | 11.68x |
| K3 64-bit FNV step | 6.0 | 1.29 | 4,392.2 | 255.81 | 731.33x | 198.71x |
| K4 atomic load | 4.0 | 0.58 | 1,182.3 | 64.49 | 295.50x | 111.35x |
| K5 row field read by offset | 7.5 | 1.08 | 33.9 | 7.31 | 4.51x | 6.76x |
| K6 CRC-32C of a 16 KB page | 12,291.3 | 1,934.21 | 131,164.7 | 42,120.38 | 10.67x | 21.78x |
| K7 filter and sum, 1,024-row batches | 1,040.8 | 62.36 | 8,235.9 | 1,573.82 | 7.91x | 25.24x |
| K8 log append, 8 threads | 51.0 | 43.80 | unsupported | unsupported | | |
| K9 B+ tree insert and lookup | 1,572.1 | 259.25 | 46,223.0 | 3,214.37 | 29.40x | 12.40x |

Ratios are Perry over C. Iteration counts are in `results.json`; the C side runs more
iterations for kernels it finishes too quickly to time (`C_SCALE` in `run_gate.py`).

### Caveats

- **Perry build.** These numbers use a release build of Perry at `885e1703b0`. Set
  `PERRY_BIN` to measure another build.
- **Instructions are not enough.** K2 runs 1.5x the instructions of C but takes 12x the
  time. Read the time ratio as well; `--gate` checks instructions only.
- **K8 has no Perry version.** `parallelMap` threads share a `SharedArrayBuffer`, but
  `Atomics.add` is not atomic across them: 8 x 125 reservations gave the expected index
  sum 499500 in only 2 of 6 runs (others 497048, 399806, 476051, 497249). A kernel built on
  that reservation cannot produce a trustworthy checksum. Recorded in `run_gate.py`.
- **Noise.** The machine's load average was between 20 and 50. Instruction counts are one
  run per count.
- **No numbers are estimated.** Each row comes from one `run_gate.py` run.
- **Iteration limits.** K8 needs `n <= 2^20` and a multiple of 8. K9's page pool holds
  8,192 pages; the sizes above use a few hundred.
- The C side uses `-O2` with default CPU flags on arm64. Matched CPU flags on both
  sides are not used yet.
