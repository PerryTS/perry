import { type u32 } from "./numbers.ts"

// What a byte adds to a CRC-32C (polynomial 0x1edc6f41, its bits reversed).
const table = new Uint32Array(256)
for (let byte = 0; byte < 256; byte++) {
  let crc = byte
  for (let bit = 0; bit < 8; bit++) crc = crc & 1 ? (crc >>> 1) ^ 0x82f63b78 : crc >>> 1
  table[byte] = crc
}

/**
 * The CRC-32C of `bytes[from]` up to and without `bytes[to]`. `crc` is 0, or
 * the CRC of the bytes before them: `crc32c(crc32c(0, a, 0, n), b, 0, m)` is the
 * CRC of both. In a native file of Perry it is the instruction of the processor.
 */
export function crc32c(crc: u32, bytes: Uint8Array, from: u32, to: u32): u32 {
  if (from >>> 0 !== from || to >>> 0 !== to || from > to || to > bytes.length) {
    throw new RangeError(`${from} to ${to} is not a range of ${bytes.length} bytes`)
  }
  let c = ~crc
  for (let i = from; i < to; i++) c = (c >>> 8) ^ table[(c ^ bytes[i]) & 255]
  return ~c >>> 0
}
