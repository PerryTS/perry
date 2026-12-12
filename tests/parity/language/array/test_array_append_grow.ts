// R-APPEND-GROW: an index append into a full array grows it the way push
// does. Every receiver shape, across every growth boundary, must read back
// exactly what was stored, and an alias must see the grown array.

interface Cap { start: number; end: number; length: number; }

function captures(count: number, base: number): Cap[] {
  const captureIndices: Cap[] = [];
  for (let i = 0; i < count; i++) {
    const start = base + i, end = start + 3;
    captureIndices[i] = { start: start, end: end, length: end - start };
  }
  return captureIndices;
}

function fillIdxObj(n: number): any[] {
  const a: any[] = [];
  for (let i = 0; i < n; i++) a[i] = { v: i };
  return a;
}

function fillIdxNum(n: number): number[] {
  const a: number[] = [];
  for (let i = 0; i < n; i++) a[i] = i * 0.5;
  return a;
}

function fillLen(n: number): any[] {
  const a: any[] = [];
  for (let i = 0; i < n; i++) a[a.length] = "s" + i;
  return a;
}

function storeAt(a: any[], i: number, v: any): void { a[i] = v; }

class Holder {
  items: any[] = [];
  add(v: any): void { this.items[this.items.length] = v; }
  put(i: number, v: any): void { this.items[i] = v; }
}

let moduleArr: any[] = [];
function fillGlobal(n: number): void {
  for (let i = 0; i < n; i++) moduleArr[i] = i + 1;
}

function check(label: string, a: any[], n: number, at: (i: number) => any): void {
  let ok = a.length === n;
  for (let i = 0; ok && i < n; i++) {
    const want = at(i);
    const got = a[i];
    ok = typeof want === "object" ? JSON.stringify(got) === JSON.stringify(want) : got === want;
  }
  console.log(label, n, ok ? "ok" : "BAD " + a.length);
}

const sizes = [0, 1, 2, 3, 4, 5, 6, 15, 16, 17, 31, 32, 33, 48, 49, 100, 1000, 2049];
for (const n of sizes) {
  check("idxObj", fillIdxObj(n), n, (i) => ({ v: i }));
  check("idxNum", fillIdxNum(n), n, (i) => i * 0.5);
  check("len", fillLen(n), n, (i) => "s" + i);
  const p: any[] = [];
  for (let i = 0; i < n; i++) storeAt(p, i, i % 3 === 0 ? { k: i } : i);
  check("param", p, n, (i) => (i % 3 === 0 ? { k: i } : i));
  const h = new Holder();
  for (let i = 0; i < n; i++) (i & 1 ? h.add(i) : h.put(i, [i]));
  check("field", h.items, n, (i) => (i & 1 ? i : [i]));
  moduleArr = [];
  fillGlobal(n);
  check("global", moduleArr, n, (i) => i + 1);
}

// The textmate shape: many small capture lists.
let sum = 0;
for (let r = 0; r < 20000; r++) {
  const c = captures(2 + (r % 9), r);
  sum += c.length + c[c.length - 1].end + c[0].start;
}
console.log("captures", sum);

// An alias taken before the growth sees every element.
const a: any[] = [];
const alias = a;
for (let i = 0; i < 40; i++) a[i] = i;
console.log("alias", alias.length, alias[39], alias === a);

// A boxed binding (captured and reassigned by a closure) gets the grown head.
let boxed: any[] = [];
const reset = () => { boxed = []; };
for (let round = 0; round < 3; round++) {
  reset();
  for (let i = 0; i < 37; i++) boxed[i] = round * 100 + i;
  console.log("boxed", round, boxed.length, boxed[0], boxed[36]);
}

// A closure that appends to a captured array.
function makeAppender() {
  const store: number[] = [];
  return { add: (v: number) => { store[store.length] = v; }, all: () => store };
}
const ap = makeAppender();
for (let i = 0; i < 50; i++) ap.add(i * 2);
console.log("closure", ap.all().length, ap.all()[49]);

// Mixed kinds across a growth: numbers, then an object at the boundary.
const mixed: any[] = [];
for (let i = 0; i < 16; i++) mixed[i] = i;
mixed[16] = { boundary: true };
mixed[17] = NaN;
mixed[18] = -0;
console.log("mixed", mixed.length, JSON.stringify(mixed[16]), Number.isNaN(mixed[17]), Object.is(mixed[18], -0));

// Shrink, then append past the old capacity.
const shrink: any[] = [];
for (let i = 0; i < 20; i++) shrink[i] = i;
shrink.length = 3;
for (let i = 3; i < 70; i++) shrink[i] = -i;
console.log("shrink", shrink.length, shrink[2], shrink[3], shrink[69]);
