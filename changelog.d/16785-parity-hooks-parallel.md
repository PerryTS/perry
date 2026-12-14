- **More parity cases run in the parallel pool.** In `scripts/parity.py`,
  `perf_hooks`, `diagnostics_channel`, `v8` and `trace_events` no longer select
  the serial lane by themselves; a case that also imports a serial module
  (`async_hooks`, `child_process`, ...) still runs one at a time. Their
  verdicts match the serial run. `async_hooks` stays serial because its
  `fs.watch` case is load-sensitive.
