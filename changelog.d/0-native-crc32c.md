- **Native files: `crc32c(crc, bytes, from, to)` from `@perryts/native`.** The
  CRC-32C of a range of a `Uint8Array`, continued from another one. In a native
  file it is the CRC-32C instruction of the processor, 8 bytes at a time, on
  x86-64 from `x86-64-v2` on and on 64-bit ARM processors that have it (Apple
  silicon by default, others with `--march`). For other processors, and in
  Node.js, Bun and regular files, it is a table loop with the same result.
