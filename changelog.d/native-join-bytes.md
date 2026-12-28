- **Native files: the bytes of a number are read with one load, in either
  order.** An expression with `|` that puts all bytes of a 2-, 4- or 8-byte
  number together, such as `(b[i] << 8) | b[i + 1]`, is one load from the start
  and, for the order the processor does not have, a swap of the bytes. LLVM
  found the second kind only at the very end. Functions that read such numbers
  are now small enough to be inlined, and two of them are compared before their
  bytes are swapped.
