- **`--emit-types` no longer writes annotations the program contradicts.** The
  build behind it inlines no call (the inliner's other passes still run), so a
  function called with both a string and an Array no longer gets
  `x: number[]`. A local initialized or written from `o.toString()` on a
  receiver that may define its own `toString` no longer gets `string`, and a
  `const` initialized with a literal keeps the literal type TypeScript gives
  it. The new `scripts/emit_types_accuracy.py` measures the annotations
  against erased TypeScript and dependency JavaScript.
