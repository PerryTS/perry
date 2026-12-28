# Whole-program analysis

Before generating code, Perry analyzes how values move through your program.
For example, if it proves that a property always occupies the same slot,
the compiler can replace a property lookup with a direct load.

## Choosing a mode

| Compile option | What happens |
| --- | --- |
| `--facts production` (default) | Perry uses the analysis only if it finishes within the budget (default: no budget) and the [memory limit](#the-memory-limit). |
| `--facts dev` | Run without a budget and stop at the first unknown value. |
| `--facts off` | Skip analysis entirely. You can also set `PERRY_PROGRAM_FACTS=0`. |

## Setting the budget

By default the analysis has **no budget**: it always runs to its end. You can
set one with `--facts-budget <UNITS>` (or `PERRY_FACTS_MAX_WORK`).
Generation, activation, restarts and every solve round share that budget.
As a starting estimate, 1,000,000,000 work units take roughly three minutes;
actual time depends on the program, machine and load. The compiler checks
the work count at intervals, so the final count can slightly exceed the
budget.

With a budget, an unfinished analysis leaves some assumptions unchecked.
Perry discards its results and continues compiling. The build succeeds and
the program may run more slowly. Here is an example of the warning on stderr.

```text
warning: perry stopped the whole-program analysis of this program at its work budget of 1,000,000,000 units, after 1,000,000,421 units of work in 184 s, before it was done.
  The program is compiled without whole-program optimization: it runs correctly, but slower.
  To let it finish, raise the budget: --facts-budget 4000000000 (or --facts-budget unlimited);
  the environment variable PERRY_FACTS_MAX_WORK does the same (0 = unlimited).
```

A larger budget can increase build time and memory use. The command-line
option takes precedence over `PERRY_FACTS_MAX_WORK`. Zero means unlimited.

```bash
perry compile app.ts -o app --facts-budget 4000000000
PERRY_FACTS_MAX_WORK=4000000000 perry compile app.ts -o app

perry compile app.ts -o app --facts-budget unlimited
PERRY_FACTS_MAX_WORK=0 perry compile app.ts -o app
```

Set `PERRY_FACTS_REPORT=1` to see how much work the analysis used and
how long it took.

## The memory limit

The analysis of a few programs needs more memory than the computer has. So
Perry stops it once the compiler holds **half of the computer's memory** (or
of the container's, where a container or control group sets a limit), and
builds the program without it. The build succeeds; the program is complete
and correct, but runs slower. The warning on stderr says so:

```text
warning: perry stopped the whole-program analysis: it needed more than 8 GB of memory of the 16 GB this build can use. The program is complete and correct, but runs slower.
  To let the analysis finish, give it more memory: --facts-memory <GB> (or unlimited). To save its time, skip it: --facts off.
```

In a container or a CI job with a memory limit, half of **that limit**
counts, however much memory the computer has: with 4 GB the analysis stops
at 2 GB. Give the job more memory, or set the limit yourself.

Where less than that is left for generating the code, that is the limit: when
`PERRY_CODEGEN_MEMORY_MB` sets what the compiler may hold, and on Linux when
other programs hold most of the memory. The warning then names both causes.

Set another limit in gigabytes with `--facts-memory` or
`PERRY_FACTS_MAX_MEMORY`; the option takes precedence, and zero means
unlimited. The budget is a separate limit: `--facts-budget unlimited` does
not lift this one.

```bash
perry compile app.ts -o app --facts-memory 12
perry compile app.ts -o app --facts-memory unlimited
```

The next build of the same source with the same options and limit skips the
analysis at once and says so. An edit, another option or another limit makes
Perry try again.

On a terminal, Perry prints a line every ten seconds while the analysis runs.
`PERRY_CODEGEN_PROGRESS=1` prints it elsewhere too.

## Finding unknown values in the compiler

Use dev mode to locate the first value that Perry cannot determine.
Perry prints `UNKNOWN SEED #1`, the reason, and the available source location
and receiver details. It exits with code 88 at that point. If it finds no
unknown value, the build can finish normally.

```bash
perry compile app.ts --facts dev
perry compile app.ts --facts dev --facts-stop-at 3
perry compile app.ts --facts dev --facts-list-unknown
```

The second command stops at the third unknown. The last lists all unknown
values in discovery order and continues compiling. These options bypass
the build cache and run without work, size, time or memory limits. Omit
`--facts-budget` and `--facts-memory` in dev mode.

The environment equivalents are `PERRY_FACTS_MODE=dev`,
`PERRY_FACTS_STOP_AT_UNKNOWN=3` and `PERRY_FACTS_UNKNOWN_SEEDS=1`. They are
one mechanism: `--facts dev` sets `PERRY_FACTS_STOP_AT_UNKNOWN` (or
`PERRY_FACTS_UNKNOWN_SEEDS`), and setting either variable alone also removes
the budget and bypasses the cache, exactly like dev mode.
