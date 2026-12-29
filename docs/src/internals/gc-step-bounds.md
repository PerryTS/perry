# How long one step can take

The collector can work in steps with a time budget (`js_gc_step_us(budget_us)`, and the steps that
an allocating program does). This page says which work the budget really limits. Read it before you
add work to a step.

The clock is read **between** units of work, never during one:

```text
do one unit
while the cycle is active and time is left: do one unit
```

So the budget is as good as the most expensive unit. A unit whose cost grows with the heap breaks
it.

| Phase | One unit | Limited by the budget |
|---|---|---|
| Marking | One object | Yes |
| Weak processing | One holder, or one `FinalizationRegistry` record | Yes |
| Last look at the roots | All the roots, and everything newly reached from them | **No, on purpose** |

## Weak processing

A `FinalizationRegistry` with a million records must not be one unit, so
`crates/perry-runtime/src/weakref/sliced.rs` keeps a cursor into the record array. An index alone
would not be safe. Between two steps the program runs, and `unregister` builds the array again
without the removed records. Everything behind them moves down, and the cursor would skip as many
records as were removed. A skipped record keeps a pointer to an object that is then freed.

The cursor therefore also holds the identity of the array and its length. If either changed, the
scan of that registry starts again. Doing so is safe, because a record that was handled is already
cleared. After `MAX_REGISTRY_RESTARTS` restarts the registry is finished in one unit, and counted as
such.

## The last look at the roots

`AtomicFinalizeSubphase::FinalRootRemark` scans every root again and traces what that adds. A root
stored late can lead to a graph of any size, so this phase has no limit. Both ways to split it are
wrong:

- **Pause in the middle of the trace.** The program can store new roots, so the scan would have to
  start again, and it might never end.
- **Pause after liveness is decided.** Weak processing must see a complete mark. In between, the
  program could read a weak target that the collector has already condemned.

So it stays whole, and it is measured on its own.

## Measuring

`PERRY_GC_DIAG=1` prints one `[gc-step-bounds]` line:

- `step_max_us`: the longest step. Compare it with `GC_NORMAL_INCREMENTAL_SOFT_PAUSE_US` and
  `GC_MUTATOR_ASSIST_SOFT_PAUSE_US`.
- `final_remark_max_us`: the phase without a limit, kept apart so that it cannot hide in the number
  above.
- `weak_steps_sliced`: whether weak processing was split at all. Zero is normal for a program with
  no weak holders, and proves nothing.
- `weak_max_records_per_step`: whether the split works. A broken one shows the length of the whole
  array here, while `weak_steps_sliced` still looks fine.
