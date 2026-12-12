// R-LOOP-NOPOLL-CLONE: loops whose hot path is call-free run a copy without the
// back-edge GC poll; every call point (cold arm) leaves that copy and replays the
// current iteration in the generic copy. Each case checks a value Node computes too.

type Range = { start: number; end: number; kind: number };

function scan(ranges: Range[], start: number, end: number): number {
  let kind = 0;
  for (const range of ranges) {
    if (range.start <= start && end <= range.end) {
      kind = range.kind;
    }
  }
  return kind;
}

function flags(ranges: Range[], start: number, end: number): number {
  let kind = 1;
  for (const range of ranges) {
    if (range.start <= start && end <= range.end) {
      kind |= 64;
    }
  }
  return kind;
}

function same(a: Uint32Array, b: Uint32Array, start: number, end: number): boolean {
  for (let at = start; at < end; at++) {
    if (a[at] !== b[at]) {
      return false;
    }
  }
  return true;
}

function sumTyped(a: Float64Array): number {
  let sum = 0;
  for (const v of a) {
    sum += v;
  }
  return sum;
}

function countHoles(a: any[]): number {
  let n = 0;
  for (const v of a) {
    if (v === undefined) n++;
  }
  return n;
}

const ranges: Range[] = [];
for (let i = 0; i < 2000; i++) ranges.push({ start: i * 10, end: i * 10 + 15, kind: i % 7 });
let acc = 0;
for (let s = 0; s < 20000; s += 37) acc += scan(ranges, s, s + 3) + flags(ranges, s, s + 1);
console.log("scan", acc);

// Growing array: push in the body is a call, the generic copy keeps the poll.
const grow = [1, 2, 3];
let seen = 0;
for (const v of grow) {
  if (grow.length < 50) grow.push(v + 1);
  seen += v;
}
console.log("grow", seen, grow.length);

// Typed arrays, including an end past the length (out-of-bounds reads are undefined).
const a = new Uint32Array(5000);
const b = new Uint32Array(5000);
for (let i = 0; i < a.length; i++) { a[i] = i * 3; b[i] = i * 3; }
console.log("same", same(a, b, 0, 5000), same(a, b, 100, 5005), same(a, b, 4990, 5000));
b[4321] = 1;
console.log("diff", same(a, b, 0, 5000), same(a, b, 0, 4321));
const f = new Float64Array(1000);
for (let i = 0; i < f.length; i++) f[i] = i / 4;
console.log("sumTyped", sumTyped(f), sumTyped(new Float64Array(0)));

// Empty array and holes.
console.log("empty", scan([], 1, 2), countHoles([]));
const holes: any[] = [1, , 3, , , 6];
holes[20] = 7;
console.log("holes", countHoles(holes));

// A getter is a call: the iteration replays in the generic copy without doubling the write.
let getterCalls = 0;
const tricky: Range[] = [];
for (let i = 0; i < 10; i++) tricky.push({ start: 0, end: 100, kind: i });
Object.defineProperty(tricky[5], "kind", { get() { getterCalls++; return 99; } });
let count = 0;
for (const r of tricky) {
  if (r.start <= 1) count += r.kind;
}
console.log("getter", count, getterCalls);

// The final write is an increment; a cold read before it must not double it.
const mixed: any[] = [1, 2, "3", 4, null, 6];
let total = 0;
for (const m of mixed) {
  total += m === null ? 0 : 1;
}
console.log("mixed", total);

// Typed receivers read through const bindings are admitted once at the copy
// entry (length and element base loaded there), and a bound that is an exact
// int32 at entry is compared as int32. Inline and out-of-line storage, empty
// owners, ends past the length, and bounds that are not int32.
function cells(n: number, seed: number) {
  const chars = new Uint32Array(n);
  const widths = new Uint8Array(n);
  for (let i = 0; i < n; i++) {
    chars[i] = 65 + ((i + seed) % 26);
    widths[i] = 1 + (i % 2);
  }
  return { chars, widths };
}
type Cells = ReturnType<typeof cells>;
function unchanged(next: Cells, prev: Cells, start: number, end: number): boolean {
  const chars = next.chars;
  const before = prev.chars;
  for (let at = start; at < end; at++) {
    if (chars[at] !== before[at]) return false;
  }
  const widths = next.widths;
  const widthsBefore = prev.widths;
  for (let at = start; at < end; at++) {
    if (widths[at] !== widthsBefore[at]) return false;
  }
  return true;
}
function unchangedAny(next: Cells, prev: Cells, start: any, end: any): number {
  const chars = next.chars;
  const before = prev.chars;
  let n = 0;
  for (let at = start; at < end; at++) {
    if (chars[at] !== before[at]) return n;
    n++;
  }
  return n;
}
const sizes = [0, 7, 120, 4800, 100000];
const lines: string[] = [];
for (const size of sizes) {
  const x = cells(size, 0), y = cells(size, 0), z = cells(size, 3);
  let same = 0;
  for (let row = 0; row * 120 < size + 240; row++) {
    if (unchanged(x, y, row * 120, (row + 1) * 120)) same++;
    if (unchanged(x, z, row * 120, (row + 1) * 120)) same += 1000;
  }
  lines.push(`${size}:${same}`);
}
console.log("cells", lines.join(" "));
const p = cells(300, 0), q = cells(300, 0);
q.chars[150] = 1;
const odd: any[] = [300, 120.5, -0, "200", 2147483648, NaN, undefined, 10.0, -5];
console.log("bounds", odd.map((e) => unchangedAny(p, q, 0, e)).join(" "), unchangedAny(p, q, 0.5, 20), unchangedAny(p, q, "3", 20), unchangedAny(p, q, -3, 4));
// An int32 start with a bound of any type: the copy compares in int32 only
// when the bound is an exact int32 at entry.
function prefix(next: Cells, prev: Cells, start: number, end: any): number {
  const chars = next.chars;
  const before = prev.chars;
  for (let at = start; at < end; at++) {
    if (chars[at] !== before[at]) return at;
  }
  return -1;
}
const ends: any[] = [300, 151, 150, 120.5, -0, "200", "x", 2147483647, 2147483648, -2147483649, NaN, undefined, null, true, 1e300];
console.log("prefix", ends.map((e, i) => prefix(p, q, (i * 7) & 63, e)).join(" "));
// An array grown by push before the loop (its header forwarded), read in a
// for-of and a counted loop, then grown again and read again; a second
// holder of the same array reads the same contents.
function grown(n: number): string {
  const ranges: { lo: number; hi: number; k: number }[] = [];
  for (let i = 0; i < n; i++) ranges.push({ lo: i * 10, hi: i * 10 + 15, k: i & 3 });
  const alias = ranges;
  const out: number[] = [];
  for (let at = 0; at < n * 10; at += 7) {
    let kind = 0;
    for (const r of ranges) {
      if (r.lo <= at && at <= r.hi) {
        kind = r.k;
      }
    }
    let hits = 0;
    for (let j = 0; j < ranges.length; j++) {
      if (ranges[j].lo <= at) hits++;
    }
    out.push(kind * 1000 + hits);
  }
  for (let i = 0; i < n; i++) ranges.push({ lo: -i, hi: i, k: 1 });
  let after = 0;
  for (const r of ranges) {
    if (r.lo <= 0) after += r.hi;
  }
  let viaAlias = 0;
  for (let j = 0; j < alias.length; j++) {
    if (alias[j].lo <= 0) viaAlias += alias[j].hi;
  }
  return `${out.length}:${out.reduce((a, b) => a + b, 0)}:${after}:${viaAlias}:${alias === ranges}`;
}
console.log("grown", [0, 1, 7, 33, 200].map(grown).join(" "));
