// `crc32c` against a CRC taken bit by bit, and against known values.
import { crc32c, type u32 } from "@perryts/native"
import { check, equal, throws } from "./check.ts"
import { atOnce, inOrder, inParts, pages, upTo } from "./programs/checksum.ts"

function bitByBit(crc: u32, bytes: Uint8Array, from: u32, to: u32): u32 {
  let c = ~crc
  for (let i = from; i < to; i++) {
    c ^= bytes[i]
    for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0x82f63b78 : c >>> 1
  }
  return ~c >>> 0
}

function filled(length: u32, value: (i: number) => number): Uint8Array {
  const bytes = new Uint8Array(length)
  for (let i = 0; i < length; i++) bytes[i] = value(i)
  return bytes
}

export function testChecksum(): void {
  // The check value of CRC-32C, and the examples of RFC 3720, B.4.
  const known: [string, Uint8Array, u32][] = [
    ["123456789", filled(9, (i) => 49 + i), 0xe3069283],
    ["32 zeros", filled(32, () => 0), 0x8a9136aa],
    ["32 bytes of ones", filled(32, () => 255), 0x62a8ab43],
    ["0 to 31", filled(32, (i) => i), 0x46dd794e],
    ["31 to 0", filled(32, (i) => 31 - i), 0x113fdb5c],
    ["nothing", new Uint8Array(0), 0],
  ]
  for (const [name, bytes, crc] of known) {
    equal(`crc32c: ${name}`, crc32c(0, bytes, 0, bytes.length), crc)
    equal(`crc32c: ${name}, in a native file`, atOnce(bytes, 0, bytes.length), crc)
  }

  // Every length at every distance from an address that divides by eight.
  const bytes = filled(4096, (i) => (Math.imul(i + 1, 0x9e3779b1) >>> 13) & 255)
  let regular = 0
  let native = 0
  for (let from = 0; from < 9; from++) {
    for (let length = 0; length < 70; length++) {
      const crc = bitByBit(0, bytes, from, from + length)
      if (crc32c(0, bytes, from, from + length) !== crc) regular++
      if (atOnce(bytes, from, from + length) !== crc) native++
    }
  }
  equal("crc32c: every short range", regular, 0)
  equal("crc32c: every short range, in a native file", native, 0)

  const view = bytes.subarray(3, 1003)
  equal("crc32c: a view", atOnce(view, 1, 999), bitByBit(0, bytes, 4, 1002))
  const whole = bitByBit(0, bytes, 5, 4091)
  let chained = 0
  for (const step of [1, 2, 3, 7, 8, 9, 64, 1000, 5000]) {
    if (inParts(bytes, 5, 4091, step) !== whole) chained++
  }
  equal("crc32c: parts give the CRC of the whole", chained, 0)
  equal("crc32c: goes on", crc32c(crc32c(0, bytes, 5, 77), bytes, 77, 4091), whole)

  const page = filled(4096, (i) => (i * 7 + (i >> 8) + 5) & 255)
  let crc = 0
  for (let i = 0; i < 3; i++) crc = bitByBit(crc, page, 0, 4096)
  equal("crc32c: a length known when compiling", pages(3, 5), crc)

  const log = new Uint8Array(3)
  equal("crc32c: arguments in order", inOrder(bytes, log), (bitByBit(1, bytes, 2, 9) ^ 3) >>> 0)
  equal("crc32c: arguments once", log.join(), "1,2,9")
  equal("crc32c: up to a 64-bit length", upTo(bytes, 4096n), bitByBit(0, bytes, 0, 4096))
  check("crc32c: a u32", crc32c(0xffffffff, bytes, 0, 9) >= 0)

  throws("crc32c: a range past the end", RangeError, () => crc32c(0, bytes, 0, 4097))
  throws("crc32c: a range that ends before it starts", RangeError, () => crc32c(0, bytes, 5, 4))
  throws("crc32c: half a byte", RangeError, () => crc32c(0, bytes, 0.5, 4))
}
