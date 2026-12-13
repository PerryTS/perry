- **GC: a birth taken through the inline allocator's slow arm while a budgeted
  full cycle marked could be swept while still live.** A cycle records each
  Eden block's TAMS (top at mark start) the first time it enters the block;
  a cell at or above it is live for the cycle with no mark bit. The slow arm
  (`js_inline_arena_slow_alloc`, `arena_alloc_slow`, and the block
  forward-scan's resync) recorded the TAMS after it had placed the cell, so
  the first cell placed in a block the cycle had not entered sat below the TAMS
  with no bit, and compiled code writes its header without a birth colour. The
  mark neither traced nor counted it, a black parent could keep it alone, and
  the sweep freed it (an array property bag, a closure or a buffer read back as
  garbage; Storage's resumable-upload loop died with a `capacity overflow`
  panic). The TAMS is now recorded before the runtime places the first cell
  in a block (`Arena::try_block_alloc`).
