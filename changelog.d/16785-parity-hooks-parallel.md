- **More parity cases run in the parallel pool.** `perf_hooks`,
  `diagnostics_channel`, `v8` and `trace_events` cases no longer run one at a
  time in `scripts/parity.py`; their verdicts match the serial run.
  `async_hooks` stays serial because its `fs.watch` case is load-sensitive.
