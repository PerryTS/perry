- **Native files: a loop up to `Number(n)` with a 64-bit `n` compares integers.**
  `i < Number(n)`, and `i < end` after `const end = Number(n)`, turned the `u64`
  or `i64` into a double and back before the loop. The comparison now uses the
  64-bit integer itself, as C does. The result is the same for every value,
  also above 2^53, where `Number(n)` rounds.
