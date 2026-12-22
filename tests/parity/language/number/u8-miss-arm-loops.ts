// R-U8-ARITH, the miss arm inside the loop forms the compiler copies or
// takes polls from: a statement whose read misses finishes in that read's
// exit, once, whatever copy of the loop it stands in. Every case counts its
// stores or writes a cursor, so a statement run twice shows.
function row(n: number, seed: number): Uint8Array {
  const r = new Uint8Array(n);
  for (let i = 0; i < n; i++) r[i] = (seed * (i + 3) * 37 + i * i + 1) & 255;
  return r;
}

// A loop without stores (it has a call-free copy) beside one with a store;
// the reads of both miss at the start, in the middle or at the end.
function scanThenStore(out: Uint8Array, a: Uint8Array, back: number, n: number): number {
  let worst = 0;
  for (let i = 0; i < n; i++) {
    const d = Math.abs(a[i] - a[i - back]);
    if (d > worst) worst = d;
  }
  let p = 0;
  for (let i = 0; i < n; i++) out[p++] = a[i] - a[i - back];
  return worst * 1000 + p;
}

// The literal trip count: no poll is needed but for the exits' calls.
function sixteen(out: Uint8Array, a: Uint8Array): void {
  for (let i = 0; i < 16; i++) out[i] = a[i] - a[i - 1];
}
function sixteenBy(out: Uint8Array, a: Uint8Array, rows: number): number {
  let p = 0;
  for (let y = 0; y < rows; y++) {
    for (let i = 0; i < 16; i++) out[p++] = a[i + y] - a[i - y];
  }
  return p;
}

// Masked indexes over tables of a known length; one table is too short.
const table = row(256, 3);
const half = row(128, 4);
function masked(out: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) out[i & 255] = table[i & 255] - half[i & 255];
}
function maskedPair(out: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) {
    out[i & 255] = table[i & 255] + half[(i + 64) & 255];
    out[(i + 1) & 255] = half[i & 255] - table[(i + 9) & 255];
  }
}

// A masked key with reads that run past the end: the store itself never
// leaves the table, so the reads' exits are the loop's only ones.
function wrapped(out: Uint8Array, a: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) out[i & 15] = a[i] - a[i + 1];
}

// A Number array drives the loop and is read between the statements.
function driven(nums: number[], out: Uint8Array, a: Uint8Array): number {
  let total = 0;
  for (let i = 0; i < nums.length; i++) {
    total += nums[i];
    out[i] = a[i] - a[i - 1];
    total += nums[i] * 2;
  }
  return total;
}

// Straight-line statements, no loop around them.
function straight(out: Uint8Array, a: Uint8Array, at: number): void {
  out[at] = a[at] - a[at - 4];
  out[at + 1] = a[at + 1] - a[at - 3];
  out[at + 2] = a[at + 2] - a[at - 2];
  out[at + 3] = a[at + 3] - a[at - 1];
}

// The cursor is read after the loop and the loop leaves early.
function until(out: Uint8Array, a: Uint8Array, stop: number): string {
  let p = 0;
  let i = 0;
  while (true) {
    if (i > stop) break;
    out[p++] = a[i] - a[i + 2];
    if (i === 5) {
      i += 3;
      continue;
    }
    i++;
  }
  return p + "/" + i;
}

// Two statements per iteration, the second one uses what the first stored.
function chained(out: Uint8Array, a: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) {
    out[i] = a[i] - a[i - 2];
    out[i + 1] = out[i] + a[i + 1];
  }
}

// Keys that are no element index: the read gives undefined and the store
// writes nothing.
function halves(out: Uint8Array, a: Uint8Array): number {
  let steps = 0;
  for (let i = -1; i < 4; i += 0.5) {
    out[i] = a[i] + a[i + 1];
    steps++;
  }
  return steps;
}

// The loop allocates: collections run between statements that miss.
function allocating(out: Uint8Array, a: Uint8Array, n: number): number {
  let held: string[] = [];
  let total = 0;
  for (let i = 0; i < n; i++) {
    out[i % out.length] = a[i % 50] - a[(i % 50) - 1];
    held.push("item " + i);
    if (held.length === 500) {
      total += held[499].length;
      held = [];
    }
  }
  return total;
}

const show = (tag: string, bytes: ArrayLike<number>, ...rest: unknown[]): void =>
  console.log(tag, Array.from(bytes).join(","), ...rest);

for (const back of [1, 4, -3, 40]) {
  const out = new Uint8Array(20);
  const r = scanThenStore(out, row(18, 7), back, 20);
  show("scan " + back, out, r);
}
for (const n of [16, 9, 0]) {
  const out = new Uint8Array(17);
  sixteen(out, row(n, 5));
  show("sixteen " + n, out);
}
{
  const out = new Uint8Array(70);
  show("rows", out, sixteenBy(out, row(17, 6), 4));
  const m = new Uint8Array(256);
  masked(m, 300);
  show("masked", m);
  maskedPair(m, 700);
  show("masked pair", m);
  const w = new Uint8Array(16);
  wrapped(w, row(40, 6), 45);
  show("wrapped", w);
  wrapped(w, row(40, 6), 39);
  show("wrapped", w);
  const dr = new Uint8Array(14);
  const nums: number[] = [];
  for (let i = 0; i < 16; i++) nums.push(i * 0.5);
  show("driven", dr, driven(nums, dr, row(12, 4)));
  const s = new Uint8Array(12);
  straight(s, row(12, 8), 0);
  straight(s, row(12, 8), 6);
  straight(s, row(7, 8), 4);
  show("straight", s);
  const u = new Uint8Array(16);
  show("until", u, until(u, row(8, 9), 11));
  const c = new Uint8Array(12);
  chained(c, row(10, 2), 12);
  show("chained", c);
  const h = new Uint8Array(6);
  show("halves", h, halves(h, row(4, 2)), Object.keys(h).length);
  const al = new Uint8Array(64);
  show("allocating", al, allocating(al, row(40, 2), 60000));
}
