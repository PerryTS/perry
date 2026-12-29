# Call cost: a C library made by Perry against the same library in C

`bench.ts` is a native file with 27 small exported functions, one for every way
a value crosses the border of a [C library](../../../docs/src/language/c-libraries.md):
numbers of every width, booleans, objects in and out, `null`, arrays of the
caller, arrays as fields, an arena, objects that are created and freed. `bench.c`
has the same functions by hand, written against the header that Perry made for
`bench.ts`. `driver.c` calls both. `callcost.sh` builds everything, compares the
machine code function by function, and times the calls.

The target is 1.00: a call into Perry's library costs what a call into the C
library costs. A result below 1.00 is an error of the benchmark until it is
explained.

## Usage

```bash
benchmarks/gates/native-call-cost/callcost.sh <path of perry>
```

It needs `cc`, `objdump`, `ar` and `python3`, and it works on Linux and macOS.
Everything is built in `out/` beside the script (`OUT=<dir>` moves it). The
steps can be run one at a time: `build`, `compare`, `time`, `report`.

| Setting | Meaning |
|---|---|
| `CC` | The C compiler, default `cc` |
| `OBJDUMP` | The disassembler, default `objdump` |
| `BUILDS` | The C builds, `name=flags;name=flags` |
| `REPS` | Repetitions of every program, default 11 |
| `SCALE` | Multiplies the number of calls, default 1 |
| `CPU` | Linux: the core that every program is pinned to, default the last one |
| `WAIT_WHILE` | A file; while it exists, no program is timed |

Results: `out/compare-<kind>-<build>.txt` lists every function with the number
of its instructions on both sides and both listings where they differ,
`out/times.txt` has every run, `out/load.txt` the load of the machine before
and after every repetition, `out/report.md` the table.

To compare Perry's code for another system with clang's, without linking or
running anything:

```bash
callcost.sh <path of perry> inspect linux-aarch64 aarch64-linux-gnu
callcost.sh <path of perry> inspect macos arm64-apple-macos
```

`CC` must be a clang for this. The headers in `cross/` stand in for the C
library of the other system.

## How it measures

- **Same header.** `bench.c` includes Perry's `bench.h`, so both libraries have
  the same functions and the same structs.
- **Same knowledge.** In TypeScript `a * b + c` rounds twice, so C is compiled
  with `-ffp-contract=off`; without it clang and gcc round once and compute
  another number. In TypeScript an array element is never a field of an object,
  which C has to be told with a local variable (`seriesAdd`).
- **Same processor.** Perry's code is for `x86-64-v3` on x86-64. The build `c-v3`
  uses `-O2 -march=x86-64-v3` and is the like-for-like comparison. The build
  `c-o2` uses `-O2` alone: what a C user gets without asking.
- **A real call.** The driver is another translation unit and nothing is
  optimised at link time. Calls into the shared library go through the PLT (on
  macOS through a stub); calls into the static library are direct. The same
  `driver.o` is linked against every library.
- **Nothing dropped.** Every call's result goes into the next call or into a sum
  that is printed, and the sums of both sides must be equal.
- **Time.** Processor time of the program (`CLOCK_PROCESS_CPUTIME_ID`) for a
  fixed number of calls after a warm-up of an eighth of them. Each program runs
  `REPS` times, Perry first in odd repetitions and last in even ones. The table
  has the median and the minimum in ns per call, the ratio of the medians, and
  the smallest and largest ratio of one repetition.
- **Instructions.** The count in the table is the number of instructions of the
  function, without the padding between functions and before loops. A jump is
  compared by the instruction it goes to, not by its distance.

The timing loop adds its own work to every call (a counter, the sum), the same
on both sides. For the shortest functions the number is therefore the cost of a
call and a return, not of the function's one or two instructions.

## Results on Linux x86-64 (preliminary)

AMD EPYC 7443P, Ubuntu 24.04, Perry's in-process LLVM 23.1.8, clang 23.1.8,
gcc 13.3.0. 11 repetitions, pinned to one core. Other programs were running on
the machine: its load was between 3.6 and 10.4 during the runs. The final
numbers are to come from a quiet machine.

### Instructions

| Perry against | shared | static |
|---|---|---|
| clang 23, `-O2 -ffp-contract=off -march=x86-64-v3` | 27 of 27 functions identical | 27 of 27 |
| clang 23, `-O2 -ffp-contract=off` | 20 of 27 | 20 of 27 |
| gcc 13, either | 0 of 27 | 0 of 27 |

Against clang without `-march`, the seven functions that differ are the ones
with floating-point numbers or a loop over an array. For `x86-64-v3` they use
AVX and AVX2, and the loop of `hash` is unrolled to 8 steps instead of 4. gcc is another compiler; every function of it starts with `endbr64`.

One byte-level difference remains with the same instructions: in `seriesTotal`
Perry's object has one jump in its 5-byte form where clang has the 2-byte form,
and 3 bytes less padding after it.

For other systems, Perry's object against clang 23 `-O2 -ffp-contract=off`,
inspected only, nothing run:

| System | Identical | Differ |
|---|---|---|
| `aarch64-linux-gnu` | 22 of 27 | `itemNew`, `seriesNew`, `seriesFree`, `seriesAdd`, `pointsArea`: same number of instructions |
| `arm64-apple-macos` | 25 of 27 | `pointsArea`, `seriesTotal`: same number |
| `x86_64-apple-macos`, with `-march=x86-64-v3` | 27 of 27 | |

Perry keeps the frame pointer where clang keeps it at `-O2` for the same system:
on 64-bit ARM in the functions that call another, here the ones that call
`malloc` or `free` (`mov x29, sp`, and on Linux a wider frame for it); on macOS
with x86-64 in every function; on Linux with x86-64 in none. A profiler or a
crash trace therefore finds the frame of a Perry function where it finds the
frame of the C function.

The functions that still differ have the same instructions in another order, or
a comparison written the other way:

- `itemNew`, `seriesNew`, `seriesFree` on Linux: clang has `mov x29, sp` right
  after the registers are saved, Perry after the arguments of the first call are
  set, and in the first two a pair of stores is swapped. clang writes unwind
  tables and Perry writes none, which native code does not need; a table fixes
  the place of that instruction. Against clang with
  `-fno-asynchronous-unwind-tables` these three are identical, 25 of 27.
- `seriesAdd` on Linux and `seriesTotal` on macOS: two neighbours are in the
  other order.
- `pointsArea`: a comparison is `>= 5` instead of `> 4` (on macOS `>= 9`
  instead of `> 8`).

### Time, Perry against clang 23 `-O2 -ffp-contract=off -march=x86-64-v3`

ns per call, medians of 11. "Spread" is the smallest and largest ratio of one
repetition.

| Call | Instructions | Shared: Perry | C | Ratio | Spread | Static: Perry | C | Ratio | Spread |
|---|---|---|---|---|---|---|---|---|---|
| `addU32` | 2 | 3.53 | 3.53 | 1.000 | 0.999 to 1.001 | 1.77 | 1.77 | 1.000 | 0.999 to 1.107 |
| `addU8` | 2 | 3.88 | 3.88 | 1.000 | 0.999 to 1.068 | 2.12 | 2.12 | 1.000 | 0.999 to 1.001 |
| `subI16` | 3 | 3.53 | 3.53 | 1.000 | 0.999 to 1.000 | 1.76 | 1.76 | 1.000 | 0.999 to 1.002 |
| `negate` | 3 | 3.53 | 3.53 | 1.000 | 0.999 to 1.001 | 2.12 | 2.12 | 1.000 | 0.999 to 1.002 |
| `isOdd` | 3 | 3.53 | 3.53 | 1.000 | 0.955 to 1.001 | 1.76 | 1.76 | 1.000 | 1.000 to 1.001 |
| `mulU64` | 3 | 3.88 | 3.88 | 1.000 | 0.999 to 1.001 | 2.12 | 2.12 | 1.000 | 0.999 to 1.001 |
| `mulAdd` | 3 | 3.53 | 3.53 | 1.000 | 0.998 to 1.001 | 2.12 | 2.12 | 1.000 | 0.999 to 1.002 |
| `scaleF32` | 2 | 3.53 | 3.53 | 1.000 | 0.999 to 1.001 | 2.12 | 2.12 | 1.000 | 0.998 to 1.001 |
| `limit` | 2 | 3.53 | 3.53 | 1.000 | 0.900 to 1.001 | 1.76 | 1.76 | 1.000 | 0.999 to 1.001 |
| `itemValue` | 2 | 3.53 | 3.53 | 1.000 | 0.999 to 1.001 | 2.83 | 2.83 | 1.000 | 0.998 to 1.002 |
| `itemSet` | 2 | 3.88 | 3.88 | 1.000 | 0.976 to 1.001 | 2.12 | 2.12 | 1.000 | 0.998 to 1.001 |
| `itemNext` | 2 | 3.53 | 3.53 | 1.000 | 0.999 to 1.001 | 1.76 | 1.76 | 1.000 | 0.617 to 1.000 |
| `valueOrZero` | 6 | 3.71 | 3.71 | 1.000 | 0.999 to 1.001 | 1.94 | 1.94 | 1.000 | 0.999 to 1.000 |
| `itemInArena` | 2 | 3.88 | 3.88 | 1.000 | 1.000 to 1.001 | 2.12 | 2.12 | 1.000 | 0.769 to 1.000 |
| `itemNew+itemFree` | 9 | 15.55 | 15.53 | 1.001 | 0.999 to 1.023 | 14.12 | 14.11 | 1.001 | 0.977 to 1.052 |
| `first` | 2 | 3.53 | 3.53 | 1.000 | 0.999 to 1.000 | 2.53 | 2.53 | 1.001 | 0.995 to 1.008 |
| `sum8` | 66 | 7.11 | 7.11 | 1.000 | 1.000 to 1.001 | 7.15 | 6.76 | 1.057 | 1.055 to 1.059 |
| `sum4096` | 66 | 185.93 | 185.84 | 1.000 | 1.000 to 1.009 | 185.83 | 186.52 | 0.996 | 0.995 to 0.997 |
| `hash16` | 50 | 22.59 | 22.58 | 1.000 | 0.999 to 1.001 | 22.58 | 22.58 | 1.000 | 1.000 to 1.000 |
| `hash4096` | 50 | 5781 | 5781 | 1.000 | 0.999 to 1.001 | 5780 | 5781 | 1.000 | 0.999 to 1.000 |
| `fillSquares64` | 72 | 8.45 | 8.45 | 1.000 | 0.999 to 1.001 | 8.44 | 8.47 | 0.997 | 0.996 to 0.998 |
| `pointId` | 4 | 3.88 | 3.88 | 1.000 | 0.999 to 1.001 | 2.82 | 2.82 | 1.000 | 0.999 to 1.000 |
| `pointsArea62` | 59 | 43.49 | 43.49 | 1.000 | 0.997 to 1.003 | 43.47 | 43.81 | 0.992 | 0.988 to 1.000 |
| `seriesNew+seriesFree` | 25 | 32.66 | 32.66 | 1.000 | 0.993 to 1.024 | 31.86 | 31.92 | 0.998 | 0.987 to 1.003 |
| `seriesAt` | 4 | 3.88 | 3.88 | 1.000 | 0.999 to 1.025 | 2.47 | 2.47 | 1.000 | 0.922 to 1.115 |
| `seriesAdd` | 11 | 3.78 | 3.78 | 1.000 | 0.999 to 1.001 | 2.02 | 2.02 | 1.000 | 0.905 to 1.001 |
| `seriesTotal16` | 67 | 11.12 | 11.12 | 1.000 | 1.000 to 1.002 | 11.12 | 11.12 | 1.000 | 0.999 to 1.001 |

Shared: every ratio of medians is 1.000 or 1.001. Static: every ratio is between
0.992 and 1.001, except `sum8`.

**`sum8`, static, 1.057 with identical instructions.** The linker put `sum` at
another place: Perry's starts at an address that ends in `a0`, C's in `b0`. The
same C built three times with clang, differing only in where functions are
aligned (default, 16 bytes, 64 bytes), takes 6.76, 7.14 and 7.11 ns in the
static program and 7.11, 6.93 and 6.71 ns in the shared one. Perry's 7.14 is
inside that range.

**Repetitions below 1.00.** A few single repetitions were one processor cycle
per call faster than the others, for instance `limit` 3.18 instead of 3.53 ns
once in 11. It happened to Perry's library and to the C library, with identical
instructions, and the medians do not move.

**`itemNew+itemFree`** was 1.001 in this run and 1.022 (shared) and 1.025
(static) in a second run of the same libraries built in another folder, again
with identical instructions. `malloc` and `free` are most of its 14 to 16 ns.
The cause was not found; the three C builds of the alignment run differ by more
(13.40 to 14.10 ns static).

### Time against the other C builds

Against clang `-O2` without `-march` everything is between 0.998 and 1.016
except three loops and, in the static program, `itemNew+itemFree` at 1.026:

| Call | Shared | Static | Why |
|---|---|---|---|
| `sum4096` | 0.670 | 0.669 | Perry adds 32 numbers per step with AVX2, C 16 with SSE2 |
| `fillSquares64` | 0.561 | 0.561 | AVX2; SSE2 has no 32-bit multiply for four numbers at once |
| `sum8` | 1.033 | 1.038 | for 8 numbers the AVX2 code has more to decide before it starts |

Against gcc 13 `-O2`, with or without `-march=x86-64-v3`, the shared library is
between 0.989 and 1.000 for every call but these:

| Call | Shared | Static | Why |
|---|---|---|---|
| `sum4096` | 0.128 | 0.116 | gcc `-O2` adds one number per step |
| `fillSquares64` | 0.315 | 0.337 | the same |
| `seriesTotal16` | 0.744 | 1.282 | gcc's loop of one number per step takes 14.46 ns in the shared library and 8.40 ns in the static one, the same code at another address |
| `sum8` | 1.211 | 1.257 | 8 numbers one by one are faster than starting the vector code; LLVM's choice, the same in clang |
| `seriesAdd` | 0.954 | 1.005 | gcc: 13 instructions, Perry 11 |
| `itemNew+itemFree` | 1.026 | 1.027 | see above |
| `subI16`, `itemNext`, `itemInArena` | 1.000 | 1.200 | one cycle; see below |
| `itemSet`, `valueOrZero` | 1.000 | 0.804, 0.923 | one cycle; see below |

**One cycle in direct calls.** LLVM 23 puts functions of a few bytes next to
each other (`itemValue`, `itemSet` and `itemNext` are 4 bytes apart), in Perry's
library and in clang's. gcc 13 starts every function at a multiple of 16. In
the static program a direct call of such a function then takes 5 or 6 cycles
depending on where it is. clang shows the same against itself: with
`-falign-functions=64`, `itemInArena`, `addU8` and `mulU64` take 1.76 ns instead
of 2.12, and `valueOrZero` 2.29 instead of 1.94. Through the PLT nothing of this
is left.

## Not measured

- macOS arm64 is not in the tables above. It was timed on an M1 with nothing else running (21 repetitions, no core pinning): against clang 23 `-O2 -ffp-contract=off`, 25 of 27 functions identical, ratio of medians 1.000 to 1.002 shared and 0.998 to 1.002 static; against Apple clang 21, 22 of 27 identical, 0.991 to 1.000 shared and 0.985 to 1.002 static. The lowest two against Apple clang, `sum4096` and `pointsArea62`, are functions for which its older LLVM writes other instructions. Before Perry kept the frame pointer, 23 of 27 were identical against clang 23 and `itemNew+itemFree` was at 0.993 static, with one instruction less than C.
- Linux arm64: instructions were compared, nothing was timed.
- Instructions executed, by a counter of the processor: `perf` was not allowed
  on the machine. The table has the instructions of each function instead,
  which are the ones executed for the functions without a loop.
- An arena that is used. `itemInArena` passes one and does not touch it; C has
  no arena to compare with.
