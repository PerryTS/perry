### runtime: the copying minor classifies a tagged reference to a young object from its region and ARENA flag

- The minor sent every reference it found in a traced slot through the full classifier, which also guards against
  words that only look like pointers (type table, size bounds, the Map start bit, the range base). A word with a
  POINTER, STRING or BIGINT tag names an object start, so those guards have nothing to reject.
- For such a word the minor now asks whether the region belongs to this heap and is published as eden or as the
  from-survivor (and is no large extent), and whether the header carries `GC_FLAG_ARENA`. Yes to both goes straight
  to the mark step; every other word, and every raw word, takes the full classifier unchanged
  (`gc/copying_pointer_set.rs`, `classify_exact_young`).
- gchostile `fragment`: 65.50e9 to 62.86e9 instructions (-4.0%), 97.9% of slot-visit classifications take the short
  answer; whole gchostile -3.0%; AWFY geomean -0.1% to -0.2%. Cycles were not resolved on the measuring host. Peak
  RSS unchanged; `.text` +7.5 KB.
- Test and debug builds, and the diagnostic collector under `PERRY_GC_VERIFY_EVACUATION`, assert for every short
  answer that the full classifier gives the same header and kind.
