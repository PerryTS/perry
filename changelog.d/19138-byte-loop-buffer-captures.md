A counted byte loop over a declared `Uint8Array` runs its call-free copy for a
Node `Buffer` too, reads tables and masks that its closure captured, and takes
an index masked by a local (`table[bytes[i] & mask]`), as the pool refill of
nanoid's `customAlphabet` does. `Uint8Array.from` and `Uint8Array.of` now type
their result, as the other typed arrays' did. These loops run 8 to 30 times as
fast.
