"use native"
import { type u8, type u32 } from "@perryts/native"

export function checksum(bytes: Uint8Array): u32 {
  let sum: u32 = 0
  for (const byte of bytes) sum = (sum * 31 + byte) >>> 0
  return sum
}
