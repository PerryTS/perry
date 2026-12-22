- **`--emit-types` no longer annotates from calls the inliner removed.** The
  build behind it skips function inlining, so a function called with both a
  string and an Array no longer gets `x: number[]`. The new
  `scripts/emit_types_accuracy.py` measures the annotations against
  erased TypeScript and dependency JavaScript.
