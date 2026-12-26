// TypeScript side of the native gate kernels K1-K9, the counterpart of kernels.c.
// Usage: kernels <name> <iterations> <seed>. Prints "<name> <iterations> <checksum>",
// the same line kernels.c prints for the same input. The fairness rule is in
// kernels.c: the iteration count and the seed come from argv here as there, so
// neither compiler knows them.
import { parallelMap } from "perry/thread";

const name: string = process.argv[2];
const n: number = Number(process.argv[3]);
const SEED: number = Number(process.argv[4]) >>> 0;

function lcg(x: number): number {
  return (Math.imul(x, 1103515245) + 12345) >>> 0;
}

function fillPages(u: Uint32Array): void {
  for (let i = 0; i < 1 << 20; i++) u[i] = i & 4095;
}

function k1Search(u: Uint32Array, count: number): number {
  let x = SEED, s = 0;
  for (let i = 0; i < count; i++) {
    x = lcg(x);
    const b = ((x >>> 8) & 255) << 12, k = (x >>> 16) & 4095;
    let lo = 0, hi = 4096;
    while (lo < hi) {
      const m = (lo + hi) >>> 1;
      if (u[b + m] < k) lo = m + 1;
      else hi = m;
    }
    s = (s + lo) >>> 0;
  }
  return s;
}

function fillK2(u: Uint32Array, seed: number): void {
  for (let i = 0; i < 1 << 20; i++) u[i] = (Math.imul(i, 0x85ebca6b) ^ seed) >>> 0;
}

function k2Seq(u: Uint32Array, count: number): number {
  let s = 0;
  for (let i = 0; i < count; i++) s = (s + u[i & 0xfffff]) >>> 0;
  return s;
}

function k3Fnv(count: number, seed: number): bigint {
  const P = 0x100000001b3n;
  let h = 0xcbf29ce484222325n ^ BigInt(seed);
  for (let i = 0; i < count; i++) h = ((h ^ BigInt(i & 255)) * P) & 0xffffffffffffffffn;
  return h;
}

function k4Atomic(u: Uint32Array, count: number): number {
  let s = 0;
  for (let i = 0; i < count; i++) s = (s + Atomics.load(u, i & 1023)) >>> 0;
  return s;
}

function k5Row(dv: DataView, count: number): number {
  let x = SEED, s = 0;
  for (let i = 0; i < count; i++) {
    x = lcg(x);
    const row = ((x >>> 8) & 32767) << 5;
    const a = dv.getUint32(row + 12, true);
    const b = dv.getUint32(row + 16, true);
    s = (s + (a ^ b)) >>> 0;
  }
  return s;
}

function crcPage(crc: number, page: Uint8Array, table: Uint32Array): number {
  let c = crc;
  for (let i = 0; i < 16384; i++) c = (c >>> 8) ^ table[(c ^ page[i]) & 255];
  return c;
}

function k6Crc(page: Uint8Array, table: Uint32Array, count: number): number {
  let crc = -1;
  for (let i = 0; i < count; i++) crc = crcPage(crc, page, table);
  return crc >>> 0;
}

function k7Filter(col: Uint32Array, count: number): number {
  let s = 0;
  for (let i = 0; i < count; i++) {
    const base = (i & 1023) << 10;
    let acc = 0;
    for (let j = 0; j < 1024; j++) {
      const v = col[base + j];
      if (v > 2048) acc += v;
    }
    s += acc;
  }
  return s;
}

// K8: eight threads append records (lsn, tid, index, hash) of four words to one
// ring, in rounds of at most LOG_RECORDS records, as kernels.c does. The ring
// and the LSN counter are shared memory; a view is made inside the callback,
// because a captured view is copied for each thread and a captured
// SharedArrayBuffer is not. The hashes of a round add up to less than 2^53;
// the sum over all rounds is 64-bit, as in C.
const LOG_RECORDS = 1 << 20;

function k8Log(count: number): bigint {
  const ringBuffer = new SharedArrayBuffer(LOG_RECORDS * 16);
  const lsnBuffer = new SharedArrayBuffer(4);
  const slots = new Uint32Array(ringBuffer);
  const counter = new Uint32Array(lsnBuffer);
  let sum = 0n;
  for (let left = count; left > 0; ) {
    const round = left < LOG_RECORDS ? left : LOG_RECORDS;
    left -= round;
    const each = Math.floor(round / 8);
    counter[0] = 0;
    parallelMap([0, 1, 2, 3, 4, 5, 6, 7], (tid: number) => {
      const ring = new Uint32Array(ringBuffer);
      const lsn = new Uint32Array(lsnBuffer);
      for (let i = 0; i < each; i++) {
        const at = Atomics.add(lsn, 0, 1);
        const h = Math.imul(Math.imul(tid, 0x9e3779b1) ^ i, 0x85ebca6b) >>> 0;
        const rec = (at & (LOG_RECORDS - 1)) * 4;
        ring[rec] = at;
        ring[rec + 1] = tid;
        ring[rec + 2] = i;
        ring[rec + 3] = h;
      }
      return 0;
    });
    const total = counter[0];
    let part = 0;
    for (let slot = 0; slot < total; slot++) part += slots[slot * 4 + 3];
    sum = (sum + BigInt(part)) & 0xffffffffffffffffn;
  }
  return sum;
}

// B+ tree, the same layout as kernels.c: 4096 u32 words per page, word 0 kind
// (0 internal, 1 leaf), word 1 count, word 2 next leaf, pairs from word 4.
const PAGE_WORDS = 4096;
// One insert may briefly hold PAGE_CAP + 1 pairs before the split.
const PAGE_CAP = (PAGE_WORDS - 6) / 2;
const MAX_PAGES = 1 << 13;

function newPage(pages: Uint32Array, st: Uint32Array, kind: number): number {
  const p = st[0];
  st[0] = p + 1;
  const g = p * PAGE_WORDS;
  pages[g] = kind;
  pages[g + 1] = 0;
  pages[g + 2] = 0;
  return p;
}

function childIndex(pages: Uint32Array, g: number, k: number): number {
  let lo = 1, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] <= k) lo = m + 1;
    else hi = m;
  }
  return lo - 1;
}

function leafLower(pages: Uint32Array, g: number, k: number): number {
  let lo = 0, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}

// Shift pairs [pos, count) up by one and store (k, v) at pos.
function insertAt(pages: Uint32Array, g: number, pos: number, k: number, v: number): void {
  const cnt = pages[g + 1];
  for (let j = cnt; j > pos; j--) {
    pages[g + 4 + 2 * j] = pages[g + 4 + 2 * (j - 1)];
    pages[g + 5 + 2 * j] = pages[g + 5 + 2 * (j - 1)];
  }
  pages[g + 4 + 2 * pos] = k;
  pages[g + 5 + 2 * pos] = v;
  pages[g + 1] = cnt + 1;
}

// Copy pairs [from, count) of src into dst starting at word 4.
function moveTail(pages: Uint32Array, src: number, from: number, dst: number): number {
  const cnt = pages[src + 1];
  const moved = cnt - from;
  for (let j = 0; j < moved; j++) {
    pages[dst + 4 + 2 * j] = pages[src + 4 + 2 * (from + j)];
    pages[dst + 5 + 2 * j] = pages[src + 5 + 2 * (from + j)];
  }
  pages[dst + 1] = moved;
  pages[src + 1] = from;
  return moved;
}

// path and idx are scratch arrays owned by the caller, so an insert allocates nothing.
function treeInsert(pages: Uint32Array, st: Uint32Array, path: Uint32Array, idx: Uint32Array, k: number, v: number): void {
  let depth = 0;
  let p = st[1];
  for (;;) {
    const g = p * PAGE_WORDS;
    if (pages[g] === 1) break;
    const i = childIndex(pages, g, k);
    path[depth] = p;
    idx[depth] = i;
    depth++;
    p = pages[g + 5 + 2 * i];
  }
  let g = p * PAGE_WORDS;
  insertAt(pages, g, leafLower(pages, g, k), k, v);
  if (pages[g + 1] <= PAGE_CAP) return;

  const mid = pages[g + 1] >>> 1;
  const q = newPage(pages, st, 1);
  const h = q * PAGE_WORDS;
  // Move the upper half of the leaf to q, then link it.
  const hc = pages[g + 1];
  for (let j = mid; j < hc; j++) {
    pages[h + 4 + 2 * (j - mid)] = pages[g + 4 + 2 * j];
    pages[h + 5 + 2 * (j - mid)] = pages[g + 5 + 2 * j];
  }
  pages[h + 1] = hc - mid;
  pages[g + 1] = mid;
  pages[h + 2] = pages[g + 2];
  pages[g + 2] = q;
  let sep = pages[h + 4];
  let right = q;

  while (depth > 0) {
    depth--;
    const pp = path[depth] * PAGE_WORDS;
    insertAt(pages, pp, idx[depth] + 1, sep, right);
    if (pages[pp + 1] <= PAGE_CAP) return;
    const pc = pages[pp + 1];
    const m = pc >>> 1;
    const r = newPage(pages, st, 0);
    const rg = r * PAGE_WORDS;
    for (let j = m; j < pc; j++) {
      pages[rg + 4 + 2 * (j - m)] = pages[pp + 4 + 2 * j];
      pages[rg + 5 + 2 * (j - m)] = pages[pp + 5 + 2 * j];
    }
    pages[rg + 1] = pc - m;
    pages[pp + 1] = m;
    sep = pages[rg + 4];
    pages[rg + 4] = 0;
    right = r;
  }
  const root = newPage(pages, st, 0);
  const rg = root * PAGE_WORDS;
  pages[rg + 4] = 0;
  pages[rg + 5] = st[1];
  pages[rg + 6] = sep;
  pages[rg + 7] = right;
  pages[rg + 1] = 2;
  st[1] = root;
}

function treeLookup(pages: Uint32Array, root: number, k: number): number {
  let p = root;
  for (;;) {
    const g = p * PAGE_WORDS;
    if (pages[g] === 1) {
      const i = leafLower(pages, g, k);
      if (i < pages[g + 1] && pages[g + 4 + 2 * i] === k) return pages[g + 5 + 2 * i] + 1;
      return 0;
    }
    p = pages[g + 5 + 2 * childIndex(pages, g, k)];
  }
}

function k9Btree(count: number): number {
  const pages = new Uint32Array(MAX_PAGES * PAGE_WORDS);
  // st[0] is the next free page, st[1] the root.
  const st = new Uint32Array(2);
  newPage(pages, st, 1);
  st[1] = 0;
  const path = new Uint32Array(16);
  const idx = new Uint32Array(16);
  let x = SEED, s = 0;
  for (let i = 0; i < count; i++) {
    x = lcg(x);
    treeInsert(pages, st, path, idx, x, i);
    s = (s + treeLookup(pages, st[1], x)) >>> 0;
  }
  return s;
}

let result: string = "";
if (name === "k1_private" || name === "k1_shared") {
  const buf = name === "k1_shared" ? new SharedArrayBuffer(4 << 20) : new ArrayBuffer(4 << 20);
  const u = new Uint32Array(buf);
  fillPages(u);
  result = String(k1Search(u, n));
} else if (name === "k2_seq_u32") {
  const u = new Uint32Array(1 << 20);
  fillK2(u, SEED);
  result = String(k2Seq(u, n));
} else if (name === "k3_fnv64") {
  result = k3Fnv(n, SEED).toString();
} else if (name === "k4_atomic_load") {
  const u = new Uint32Array(new SharedArrayBuffer(4096));
  for (let i = 0; i < 1024; i++) u[i] = (Math.imul(i, 2654435761) ^ SEED) >>> 0;
  result = String(k4Atomic(u, n));
} else if (name === "k5_row_field") {
  const dv = new DataView(new ArrayBuffer(1 << 20));
  for (let i = 0; i < 1 << 20; i++) dv.setUint8(i, (i * 131 + 7 + SEED) & 255);
  result = String(k5Row(dv, n));
} else if (name === "k6_crc32c_page") {
  const table = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0x82f63b78 : c >>> 1;
    table[i] = c;
  }
  const page = new Uint8Array(16384);
  for (let i = 0; i < 16384; i++) page[i] = (i * 7 + (i >> 8) + SEED) & 255;
  result = String(k6Crc(page, table, n));
} else if (name === "k7_filter_sum") {
  const col = new Uint32Array(1 << 20);
  for (let i = 0; i < 1 << 20; i++) col[i] = (i * 37 + (i >> 10) + SEED) & 4095;
  result = String(k7Filter(col, n));
} else if (name === "k8_log_append") {
  result = k8Log(n).toString();
} else if (name === "k9_btree") {
  result = String(k9Btree(n));
} else {
  console.log("unknown kernel " + name);
}
console.log(name + " " + n + " " + result);
