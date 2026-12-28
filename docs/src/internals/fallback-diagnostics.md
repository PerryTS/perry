# Generic fallback diagnostics

A report of every place where the compiler emitted a slow, general operation instead of a direct
one, with the reason. For work on the speed of a program or of a lowering.

```sh
PERRY_FALLBACK_DIAG=1 perry compile app.ts -o app
```

This writes `app.fallback.json` beside the program. Each record has:

- the operation: a property read or write, a computed access, a presence check, a call, or the
  creation of an object;
- the decision in the compiler that chose it, and which proof was refused;
- what the [facts](program-facts.md) knew about the receiver, and where an unknown value came from;
- the property name, the generated function and block, and the place in the source.

A record with `approximate: true` points to the nearest enclosing expression that has a position,
not to the operation itself. If the analysis was stopped, the report says so.

## Joining it with a profile

The report also holds the machine address of each place, so a profiler's samples can be matched with
it, inlined copies included. `text_sha256` ties the report to the `.text` section of that program.
The labels are LLVM pseudo-probes, which are removed from the program afterwards: it contains no
counters and no extra instructions.

Two passes that merge equal calls are off in such a build. Before you use its profile, compare the
number of instructions it executes with a normal build.

## Limits

- It needs `llvm-objcopy` or `objcopy`, and decoding of addresses is tested on 64-bit Linux only.
  Where the labels cannot be read, the build fails; it does not write a partial report.
- The object, build and link caches are not used, so the build takes as long as the first one.

To check a change here, after `cargo build-perry --release`:

```sh
PERRY_RUNTIME_DIR=target/release python3 scripts/test/fallback_diagnostics.py target/release/perry
```
