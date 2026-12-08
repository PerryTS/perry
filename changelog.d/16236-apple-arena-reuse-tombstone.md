- **macOS: `region reuse failed` after a moving minor.** Retiring an idle Eden
  block (`ArenaBlock::retire_extent`) left its `idle_pages_discarded` flag set,
  so a later `set_current` on that tombstone slot called `region::reuse(null, 0)`.
  Since the in-band block metadata moved the call to `(data - META, len + META)`,
  that became `madvise(0xffffffffffffc000, 0x4000, MADV_FREE_REUSE)`, which XNU
  rejects with EINVAL. A tombstone now carries no discard state. The six Apple
  arena/region unit tests that still assumed 1 MiB blocks without in-band
  `META` are updated to the current layout (#16236).
