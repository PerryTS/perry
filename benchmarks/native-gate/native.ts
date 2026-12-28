"use native"
// The kernels of kernels.c in native TypeScript. native-main.ts prints the same
// line for the same input; the fairness rule is in kernels.c.
import { addressOf, alloc, crc32c, free, fromAddress, join, thread, type Thread, u8, u32, type u64 } from "@perryts/native"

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

// The register goes from page to page as it is, as in C; `crc32c` takes and gives
// it inverted.
export function k6(count: u32, seed: u32): u32 {
  using page = alloc(u8, 16384)
  for (let i = 0; i < 16384; i++) page[i] = i * 7 + (i >> 8) + seed
  let crc: u32 = 0
  for (let i = 0; i < count; i++) crc = crc32c(crc, page, 0, 16384)
  return ~crc >>> 0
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

// K8: eight threads append records (lsn, tid, index, hash) of four words to one
// ring, in rounds of at most LOG_RECORDS records, as kernels.c does. `lsn` is
// an array of one element, the counter. The loop counter is 64-bit and the
// index its low 32 bits, as in C.
const LOG_RECORDS = 1 << 20
const LOG_THREADS = 8

class LogJob {
  ring: Uint32Array | null = null
  lsn: Uint32Array | null = null
  n: u64 = 0n
  tid: u32 = 0
  worker: Thread | null = null
}

function logThread(job: LogJob): void {
  const ring = job.ring, lsn = job.lsn, n = job.n, tid = job.tid
  if (ring === null || lsn === null) return
  for (let i: u64 = 0n; i < n; i++) {
    const at = Atomics.add(lsn, 0, 1)
    const index: u32 = Number(BigInt.asUintN(32, i))
    const h = Math.imul(Math.imul(tid, 0x9e3779b1) ^ index, 0x85ebca6b)
    const rec = (at & (LOG_RECORDS - 1)) * 4
    ring[rec] = at
    ring[rec + 1] = tid
    ring[rec + 2] = index
    ring[rec + 3] = h
  }
}

export function k8(count: u32, seed: u32): u64 {
  const ring = alloc(u32, LOG_RECORDS * 4), lsn = alloc(u32, 1), jobs = alloc(LogJob, LOG_THREADS)
  for (let t = 0; t < LOG_THREADS; t++) {
    const job = jobs[t]
    job.ring = ring
    job.lsn = lsn
    job.tid = t
  }
  let sum: u64 = 0n
  for (let left = count; left > 0; ) {
    const round = left < LOG_RECORDS ? left : LOG_RECORDS
    left -= round
    lsn[0] = 0
    for (const job of jobs) {
      job.n = BigInt(round >>> 3)
      job.worker = thread(logThread, job)
    }
    for (const job of jobs) {
      const worker = job.worker
      if (worker !== null) join(worker)
    }
    const total = lsn[0]
    for (let slot = 0; slot < total; slot++) sum = BigInt.asUintN(64, sum + BigInt(ring[slot * 4 + 3]))
  }
  free(jobs)
  free(lsn)
  free(ring)
  return sum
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
