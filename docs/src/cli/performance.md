# Size, speed and memory

This page is for programs that must be smaller, start faster or use less memory, and for
compiles that take too long. A normal compile already optimizes: measure before you change
something here, and again after. The [benchmark page](https://github.com/PerryTS/perry/tree/benchmarks)
shows how Perry's own test programs compare with Node, and their trend.

| You want | Try |
|---|---|
| to know what takes space | `--report-size` writes `<output>.size-report.md` |
| a smaller program | [Smaller programs](#smaller-programs) |
| a faster start of a large program | [Function order](#function-order) |
| faster loops over numbers | [Faster arithmetic](#fast-math), [`--march`](flags.md#processors) |
| to know why a loop is slow | [`--opt-report`](debugging.md#the-program-is-slow) |
| less memory at run time on Linux | [`MIMALLOC_ALLOW_THP=0`](#memory-on-linux) |
| a faster compile | [`--debug`](flags.md#debug-builds), [Whole-program analysis](#whole-program-analysis) |

## Smaller programs

Perry links only the parts of its runtime that the program uses, so each import and each
large built-in, such as `Intl`, adds to the size.

- Code from a text (`eval`, `new Function`) links almost everything. Avoid it, or leave parts
  out with [`dynamicCode.exclude`](package-json.md#dynamiccode).
- `--function-source header` leaves the source text of functions out. `toString()` then
  shows only the name and the parameters.
- [`--define`](build-values.md) removes code that a constant switches off.
- A program that only prints constant texts links no runtime at all:

```typescript
{{#include ../../examples/runtime/tiny_program.ts}}
```

  This happens by itself on 64-bit Linux and macOS, for the web and for WASI preview 1. `-v`
  says whether it did, and why not.

## Memory on Linux

A short program can use less memory if you start it like this:

```sh
MIMALLOC_ALLOW_THP=0 ./app
```

It turns large memory pages off. A program that creates many objects can become slower. The
variable must be set before the program starts.

## Faster arithmetic (`--fast-math`) {#fast-math}

Perry calculates like Node.js. `--fast-math` lets the compiler reorder additions and
multiplications, which makes some loops over numbers faster, and **the last digits of a
result can differ**. It helps loops such as `sum += 1`; most programs do not get faster. Do
not use it for money, for hashes or where two computers must get the same number.

```bash
perry compile app.ts -o app --fast-math
```

| Setting | What it allows |
|---|---|
| `--fast-math`, `PERRY_FAST_MATH=1`, `"fastMath": true` | Another order of the operations, and what `--fp-contract fast` allows |
| `--fp-contract on` or `fast`, `PERRY_FP_CONTRACT`, `"fpContract": "on"` | Only to join `a * b + c` into one step, which rounds once instead of twice |
| `--fast-math --fp-contract off` | Only another order |

`NaN`, `Infinity` and `-0` stay correct in every mode.

## Function order

A large program starts faster, and keeps less of its file in memory, if the functions that
run first lie together. Record one run, then compile with the recording:

```sh
perry compile src/main.ts -o app-rec --record-function-order
PERRY_FUNCTION_ORDER_OUT=app.fnorder ./app-rec    # use the program as usual, then stop it
perry compile src/main.ts -o app --function-order app.fnorder
```

- Do not ship the recording program; it is slower.
- Perry adds to an existing recording. Delete the file to start again.
- A recording of an older version still works. Names that no longer exist are ignored.
- The file has one function per line, and you can edit it.

It works on Linux, Android, macOS and iOS. On Windows and for WebAssembly it changes
nothing. To include the functions of Perry's runtime, record with Linux `perf`:
`scripts/build/record_function_order.py` in Perry's repository does it.

## Whole-program analysis

Before it writes code, Perry follows the values through the whole program. If a property is
always in the same place, for example, the program reads it directly. This makes programs
faster and compiles slower.

| Flag | What it does |
|---|---|
| `--facts off` | Skips the analysis. The program does the same, slower. |
| `--facts-budget <UNITS>` | Stops the analysis after this much work (default: `unlimited`) |
| `--facts-memory <GB>` | Stops it when the compiler holds this much memory (default: half of the memory of the computer or container) |

If the analysis stops at a limit, Perry prints a warning and compiles without it. **The
program is complete and correct, and runs slower.** To let it finish, raise the limit named
in the warning:

```bash
perry compile app.ts -o app --facts-memory 12
perry compile app.ts -o app --facts-budget 4000000000
```

The next compile of the same source with the same limit skips the analysis at once.
`PERRY_FACTS_REPORT=1` shows how much work and time it took.

After **30 minutes** Perry stops the analysis in the same way. `PERRY_FACTS_BUDGET_SECS`
sets another limit in seconds; zero means no limit.

### Values that the analysis cannot know

`--facts dev` stops at the first value that Perry cannot follow, with its place and the
reason, and ends with code 88. It uses no cache and no limits.

```bash
perry compile app.ts --facts dev                       # the first one
perry compile app.ts --facts dev --facts-stop-at 3     # the third one
perry compile app.ts --facts dev --facts-list-unknown  # all of them, and compile
```
