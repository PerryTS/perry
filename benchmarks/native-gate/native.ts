"use native"
// The kernels of kernels.c in native TypeScript. native-main.ts prints the same
// line for the same input; the fairness rule is in kernels.c.
import { addressOf, alloc, free, fromAddress, u8, u32, type u64 } from "@perryts/native"

function lcg(x: u32): u32 { return (Math.imul(x, 1103515245) + 12345) >>> 0 }

export function k1(count: u32, seed: u32): u32 {
  using u = alloc(u32, 1 << 20)
  for (let i = 0; i < 1 << 20; i++) u[i] = i & 4095
  let x = seed, s: u32 = 0
  for (let i = 0; i < count; i++) {
    x = lcg(x)
    const b = ((x >>> 8) & 255) << 12, k = (x >>> 16) & 4095
    let lo: u32 = 0, hi: u32 = 4096
    while (lo < hi) {
      const m = (lo + hi) >>> 1
      if (u[b + m] < k) lo = m + 1
      else hi = m
    }
    s = (s + lo) >>> 0
  }
  return s
}

export function k2(count: u32, seed: u32): u32 {
  using u = alloc(u32, 1 << 20)
  for (let i = 0; i < 1 << 20; i++) u[i] = Math.imul(i, 0x85ebca6b) ^ seed
  let s: u32 = 0
  for (let i = 0; i < count; i++) s = (s + u[i & 0xfffff]) >>> 0
  return s
}

export function k5(count: u32, seed: u32): u32 {
  using buf = alloc(u8, 1 << 20)
  for (let i = 0; i < 1 << 20; i++) buf[i] = i * 131 + 7 + seed
  const words = fromAddress(u32, addressOf(buf), 1 << 18)
  let x = seed, s: u32 = 0
  for (let i = 0; i < count; i++) {
    x = lcg(x)
    const row = ((x >>> 8) & 32767) << 3
    s = (s + (words[row + 3] ^ words[row + 4])) >>> 0
  }
  return s
}

export function k3(count: u32, seed: u32): u64 {
  let h: u64 = 0xcbf29ce484222325n ^ BigInt(seed)
  for (let i = 0; i < count; i++) h = BigInt.asUintN(64, (h ^ BigInt(i & 255)) * 0x100000001b3n)
  return h
}

export function k7(count: u32, seed: u32): number {
  using col = alloc(u32, 1 << 20)
  for (let i = 0; i < 1 << 20; i++) col[i] = (i * 37 + (i >> 10) + seed) & 4095
  let s = 0
  for (let i = 0; i < count; i++) {
    const base = (i & 1023) << 10
    let sum = 0
    for (let j = 0; j < 1024; j++) {
      const v = col[base + j]
      if (v > 2048) sum += v
    }
    s += sum
  }
  return s
}

// B+ tree, the same layout as kernels.c: 4096 words per page, word 0 kind
// (0 internal, 1 leaf), word 1 count, word 2 next leaf, pairs from word 4.
const PAGE_WORDS = 4096
// One insert may briefly hold PAGE_CAP + 1 pairs before the split.
const PAGE_CAP = (PAGE_WORDS - 6) / 2
const MAX_PAGES = 1 << 13

class Tree {
  pages: Uint32Array
  path: Uint32Array
  idx: Uint32Array
  next: u32 = 0
  root: u32 = 0
  constructor(pages: Uint32Array, path: Uint32Array, idx: Uint32Array) {
    this.pages = pages
    this.path = path
    this.idx = idx
    this.root = this.newPage(1)
  }
  newPage(kind: u32): u32 {
    const p = this.next++
    const g = p * PAGE_WORDS
    this.pages[g] = kind
    this.pages[g + 1] = 0
    this.pages[g + 2] = 0
    return p
  }
  childIndex(g: u32, k: u32): u32 {
    const pages = this.pages
    let lo: u32 = 1, hi: u32 = pages[g + 1]
    while (lo < hi) {
      const m = (lo + hi) >>> 1
      if (pages[g + 4 + 2 * m] <= k) lo = m + 1
      else hi = m
    }
    return lo - 1
  }
  leafLower(g: u32, k: u32): u32 {
    const pages = this.pages
    let lo: u32 = 0, hi: u32 = pages[g + 1]
    while (lo < hi) {
      const m = (lo + hi) >>> 1
      if (pages[g + 4 + 2 * m] < k) lo = m + 1
      else hi = m
    }
    return lo
  }
  insertAt(g: u32, pos: u32, k: u32, v: u32): void {
    const pages = this.pages, count = pages[g + 1], at = g + 4 + 2 * pos
    pages.copyWithin(at + 2, at, g + 4 + 2 * count)
    pages[at] = k
    pages[at + 1] = v
    pages[g + 1] = count + 1
  }
  // Moves the pairs from `from` on to a new page.
  split(g: u32, from: u32, kind: u32): u32 {
    const pages = this.pages, q = this.newPage(kind), h = q * PAGE_WORDS, count = pages[g + 1]
    pages.copyWithin(h + 4, g + 4 + 2 * from, g + 4 + 2 * count)
    pages[h + 1] = count - from
    pages[g + 1] = from
    return q
  }
  insert(k: u32, v: u32): void {
    const pages = this.pages, path = this.path, idx = this.idx
    let depth: u32 = 0, p = this.root
    while (pages[p * PAGE_WORDS] !== 1) {
      const i = this.childIndex(p * PAGE_WORDS, k)
      path[depth] = p
      idx[depth++] = i
      p = pages[p * PAGE_WORDS + 5 + 2 * i]
    }
    const g: u32 = p * PAGE_WORDS
    this.insertAt(g, this.leafLower(g, k), k, v)
    if (pages[g + 1] <= PAGE_CAP) return
    let right = this.split(g, pages[g + 1] >>> 1, 1)
    const h: u32 = right * PAGE_WORDS
    pages[h + 2] = pages[g + 2]
    pages[g + 2] = right
    let sep = pages[h + 4]
    while (depth > 0) {
      depth--
      const pp: u32 = path[depth] * PAGE_WORDS
      this.insertAt(pp, idx[depth] + 1, sep, right)
      if (pages[pp + 1] <= PAGE_CAP) return
      right = this.split(pp, pages[pp + 1] >>> 1, 0)
      sep = pages[right * PAGE_WORDS + 4]
      pages[right * PAGE_WORDS + 4] = 0
    }
    const root = this.newPage(0), rg: u32 = root * PAGE_WORDS
    pages[rg + 4] = 0
    pages[rg + 5] = this.root
    pages[rg + 6] = sep
    pages[rg + 7] = right
    pages[rg + 1] = 2
    this.root = root
  }
  lookup(k: u32): u32 {
    const pages = this.pages
    let p = this.root
    while (true) {
      const g: u32 = p * PAGE_WORDS
      if (pages[g] === 1) {
        const i = this.leafLower(g, k)
        return i < pages[g + 1] && pages[g + 4 + 2 * i] === k ? pages[g + 5 + 2 * i] + 1 : 0
      }
      p = pages[g + 5 + 2 * this.childIndex(g, k)]
    }
  }
}

export function k9(count: u32, seed: u32): u32 {
  using pages = alloc(u32, MAX_PAGES * PAGE_WORDS), path = alloc(u32, 16), idx = alloc(u32, 16)
  const tree = new Tree(pages, path, idx)
  let x = seed, s: u32 = 0
  for (let i = 0; i < count; i++) {
    x = lcg(x)
    tree.insert(x, i)
    s = (s + tree.lookup(x)) >>> 0
  }
  free(tree)
  return s
}
