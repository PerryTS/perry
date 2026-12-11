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
