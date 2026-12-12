# Known issue: a thread can read a moving object of another agent

A `perry/thread` agent that calls a function naming a module-scope object or
array reads that object in place, in the heap of the agent that created it.
That agent's collector moves the object without stopping the reader, so the
reader can see a wrong value or fault.

Status: open. It exists without import linking (`main` at 1159df86f7), for a
`const` of the same file, under an ordinary collection.

## Why

Agents share module globals and each owns a moving heap. Strings and BigInts
are already known to be unsafe to read this way:
`crates/perry-codegen/src/codegen/global_transfer.rs`, lines 5-8, says that
the owner's collector rewrites the canonical slot, "never the address another
agent loaded from it", and that "no agent but the owner may read a heap leaf
out of the canonical slot". Those bindings get a copy per agent. Objects and
arrays have no such plan, and no pinning, non-moving space or immutability
rule was found for them. This is from reading the code, not from an audit of
the collector.

The compile-time check on closures passed to `spawn`, `parallelMap` and
`parallelFilter` (#6185) refuses a module-scope object named in the closure
itself. It does not see through a call to a named function, and it does not
apply to an import, which such a closure reads as it did before import linking.

## Measurements

A thread reads tables while the main agent allocates and collects (arm64
macOS, instrumented runtime). Runs with at least one wrong read:

| Program | Compiler | Runs per mode | Normal GC | Forced evacuation | Evacuation, from-space protected |
|---|---|---|---|---|---|
| 1 array, 1 object, same file | main | 25 | 0 | 7 | 3 |
| 1 array, 1 object, same file | import linking | 25 | 0 | 4 | 5 |
| 1 array, 1 object, imported | main | 25 | 25 | 25 | 25 |
| 1 array, 1 object, imported | import linking | 25 | 0 | 0 | 0 |
| 40 arrays, 40 objects, same file | main | 20 | 3 | 5 | 3 |
| 40 arrays, 40 objects, same file | import linking | 20 | 2 | 3 | 4 |
| 40 arrays, 40 objects, imported | main | 20 | 20 | 20 | 20 (one is a crash, signal 10) |
| 40 arrays, 40 objects, imported | import linking | 20 | 0 | 0 | 0 |

Without import linking an imported table reads as `NaN` in a thread. With it,
0 of 135 runs had a wrong read. That is "not observed", not a guarantee: the
read is the same kind as the same-file one, and why it does better is unknown.

No suite test covers this: the same-file case fails at random, and the imported
case would assert what nothing guarantees.

## Follow-up (not started)

One fix should cover same-file and imported bindings. Candidates:

1. A copy per agent, as `global_transfer.rs` does for strings and BigInts. A
   mutable object then no longer shares later writes with other agents.
2. Pinning: an object reachable from a module global that a thread can read
   never moves. Everything reachable from it needs the same treatment.
