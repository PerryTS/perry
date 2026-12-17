# Whole-program analysis

Before generating code, Perry analyzes how values move through your program.
For example, if it proves that a property always occupies the same slot,
the compiler can replace a property lookup with a direct load.

## Choosing a mode

| Compile option | What happens |
| --- | --- |
| `--facts production` (default) | Perry uses the analysis only if it finishes within the budget. |
| `--facts off` | Skip analysis entirely. You can also set `PERRY_PROGRAM_FACTS=0`. |

## Setting the budget

Generation, activation, restarts and every solve round share a budget of
**1,000,000,000 work units** by default. Allow roughly three minutes as a
starting estimate. Actual time depends on the program, machine and load.
The compiler checks the work count at intervals, so the final count can
slightly exceed the budget.

In production mode, an unfinished analysis leaves some assumptions unchecked.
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
