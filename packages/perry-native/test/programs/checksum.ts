"use native"
import { alloc, crc32c, u8, type i64, type u32 } from "@perryts/native"

// The CRC of a range, taken in parts of `step` bytes that each go on from the
// one before.
export function inParts(bytes: Uint8Array, from: u32, to: u32, step: u32): u32 {
  let crc: u32 = 0
  for (let at = from; at < to; at += step) {
    crc = crc32c(crc, bytes, at, Math.min(at + step, to))
  }
  return crc
}

export function atOnce(bytes: Uint8Array, from: u32, to: u32): u32 {
  return crc32c(0, bytes, from, to)
}

// A length known when compiling, over memory of the program itself.
export function pages(count: u32, seed: u32): u32 {
  using page = alloc(u8, 4096)
  for (let i = 0; i < page.length; i++) page[i] = i * 7 + (i >> 8) + seed
  let crc: u32 = 0
  for (let i = 0; i < count; i++) crc = crc32c(crc, page, 0, 4096)
  return crc
}

// Each argument is read once, in its order.
export function inOrder(bytes: Uint8Array, log: Uint8Array): u32 {
  let at: u32 = 0
  const crc = crc32c((log[at++] = 1), bytes, (log[at++] = 2), (log[at++] = 9))
  return (crc ^ at) >>> 0
}

export function upTo(bytes: Uint8Array, length: i64): u32 {
  return crc32c(0, bytes, 0, Number(length))
}
