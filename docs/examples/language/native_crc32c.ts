"use native"
import { crc32c, type u32 } from "@perryts/native"

export function pageChecksum(header: Uint8Array, page: Uint8Array): u32 {
  const crc = crc32c(0, header, 0, header.length)
  return crc32c(crc, page, 0, page.length)
}
