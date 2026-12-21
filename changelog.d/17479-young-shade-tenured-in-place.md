- **A budgeted full keeps what an in-place-promoted object holds.** A tenured
  object still in a young block (a minor that moved nothing promoted it in
  place) is outside a budgeted old-generation full, which never traces it, and
  the snapshot's young-region shade skipped it as tenured. An old or native
  cell reachable only through it was swept live: a zlib stream lost its
  payload mid-pump. The shade now covers every object in a young block.
