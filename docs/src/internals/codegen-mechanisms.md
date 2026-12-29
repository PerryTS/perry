# Cached concatenation and parallel lowering

Two mechanisms of `perry-codegen` whose rules are not obvious from the generated code.

## A cache at each concatenation

`"field_" + j` in a loop builds the same few strings again and again. Where the left side is a
string literal and the right side is a **proven small** integer, the compiler gives the place a
table of 32 strings (`crates/perry-codegen/src/concat_site_cache.rs`).

| Right side | Condition |
|---|---|
| A constant | 0 to 255 |
| A loop variable | Proven to stay between 0 and 255 |
| `x % C` | `C` is a constant from 1 to 256 |

A value from 0 to 31 can use the table. Everything else, and a negative remainder, calls the
ordinary helper. The limit of 255 exists because the test is pure cost for a loop that runs far past
the table. Each filled slot is a GC root. `PERRY_CONCAT_SITE_CACHE=0`, set while compiling, turns it
off.

To see whether a program uses it, compile with `--trace llvm` and count **calls** of
`js_string_concat_site_value` in the IR; a `declare` line is not one. The calls count fills, not
hits. A benchmark that gains from this says nothing about another program: first check that its code
has the shape.

## Lowering functions in parallel

A module with at least 64 independent functions is lowered by several threads. The module's own
thread starts at the front of the list as the serial loop does, and helpers take groups from the
back. A helper needs a CPU slot and memory from the budget of the compilation, so there are never
more threads than slots. The default is at most eight for a module.

The results are merged in the order of the source, with their symbols, facts and metadata, so the
output does not depend on the number of threads. Reports that record decisions (`--opt-report`,
fallback and region diagnostics, type-feedback profiles) use one thread.

`PERRY_LOWERING_JOBS=1` selects one thread. It is not part of the cache key, because it does not
change the code; turn the object cache off when you compare.
