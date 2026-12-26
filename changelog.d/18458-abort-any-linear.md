`AbortSignal.any()` and the `signal` option of `addEventListener` no longer scan the listeners of the source signal. Combining one long-lived signal 8,000 times takes 250 times fewer instructions.
