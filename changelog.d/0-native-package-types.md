- **`@perryts/native` 0.2.0.** `alloc(u32, n)`, `a.alloc(u32, n)` and
  `fromAddress(u32, address, n)` were typed as a `Uint8Array`, `i64` ones as a
  `BigUint64Array` and `f64` ones as a `Float32Array`. Each type of number now
  gives its own array. Only the types change. New since 0.1.0: `thread` and
  `join`, the C functions of `@perryts/native/c`, and `crc32c`.
