- **macOS: `region reuse failed` after a moving minor.** Retiring an idle Eden
  block (`ArenaBlock::retire_extent`) left its `idle_pages_discarded` flag set,
  so a later `set_current` on that tombstone slot called `region::reuse(null, 0)`.
  With in-band block metadata that call advises `(data - META, len + META)`,
  here `madvise(0xffffffffffffc000, 0x4000, MADV_FREE_REUSE)`, and XNU rejects
  it with EINVAL. A tombstone now carries no discard state. The six Apple
  arena/region unit tests that expected 1 MiB blocks without in-band
  `META` are updated to the current layout (#16236).
