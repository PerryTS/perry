"use native"
import { addressOf, free, fromAddress, type u32, type u64 } from "@perryts/native"

// A page reference: the address of a loaded page, or a page number with the
// lowest bit set.
class Page {
  id: u32 = 0
  lsn: u64 = 0n
}

export function load(id: u32): Page {
  const page = new Page()
  page.id = id
  return page
}

export function pageAt(ref: u64): Page {
  return fromAddress(Page, ref)
}

export function release(page: Page): void {
  free(page)
}

export function loaded(page: Page): u64 {
  return addressOf(page)
}

export function onDisk(id: u32): u64 {
  return (BigInt(id) << 1n) | 1n
}

export function isLoaded(ref: u64): boolean {
  return (ref & 1n) === 0n
}

export function pageId(ref: u64): u32 {
  return isLoaded(ref) ? fromAddress(Page, ref).id : Number(ref >> 1n)
}

export function evict(ref: u64): u64 {
  const page = fromAddress(Page, ref)
  const id = page.id
  free(page)
  return onDisk(id)
}
