FinalizationRegistry cleanup now runs as one job per registry, as in node, not
one queued tick per collected cell. The job takes the registry's collected
cells one at a time from the registry itself, so delivering ~300k cleanup
callbacks no longer allocates a tick, an async resource and four GC handles per
cell: the weak phase of the GC hostile benchmark peaks at 255 MiB instead of
398 MiB and runs 5.8% fewer instructions. Observable order now matches node:
one registry's callbacks run back to back, then the ticks and microtasks they
queued, then the next registry; cells that die during a callback's gc() run in
the same job; a throwing callback reaches 'uncaughtException' at once and the
registry's remaining cells run in a later job; callbacks see
executionAsyncId() 0 and no async_hooks init.
