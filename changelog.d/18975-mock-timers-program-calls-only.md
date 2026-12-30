`mock.timers` replaces only the timer functions that the program calls. The
callbacks of `fs`, `crypto`, `child_process`, `zlib`, `dns`, streams and `http`
no longer wait for `tick()`, and `fs.utimes`, `Intl.DateTimeFormat` and
`v8.GCProfiler` read the system clock under a mocked `Date`.
`AbortSignal.timeout` is an API of its own in `enable({ apis })`, as in Node,
and mocked callbacks run with `this` undefined.
