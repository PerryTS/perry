Fixed `new Uint8Array([1e20])`, `Uint8Array.from`, `Uint8Array.of` and `Buffer.from` with numbers of 2^63 and more: a byte was 255 instead of the value modulo 256.
