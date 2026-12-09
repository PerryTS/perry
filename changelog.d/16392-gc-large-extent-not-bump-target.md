- **GC: small objects overwritten in a large extent's slack.** Installing a
  dedicated large extent for an old object larger than a block also made it
  the bump target, so later small objects could be bumped into its slack,
  where the walkers, the sweep and the young-large release never see them;
  reusing the extent then overwrote them. The large object is now allocated
  by block index and the bump target stays on an ordinary block.
