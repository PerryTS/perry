// A local read from an integer element, written again by a loop the compiler
// runs on raw element pointers, then read as an integer: a compare, a key, a
// bitwise operand and a sum all see the last value the loop wrote.
const out: string[] = [];
function uses(b: Uint8Array, v: number): string {
  return v + "," + (v + 1) + "," + (v < 5) + "," + (v | 0) + "," + b[v] + "," + b[v + 1];
}
function forLoop(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0];
  for (let q = 0; q < n; q++) hi = b[q + 1];
  return (hi + 1) + "," + (hi < 5) + "," + (hi | 0) + "," + b[hi] + "," + b[hi + 1] + " " + uses(b, hi);
}
function downward(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0];
  for (let q = n; q > 0; q--) hi = b[q];
  return (hi + 1) + "," + (hi < 5) + "," + (hi | 0) + "," + b[hi] + "," + b[hi + 1];
}
function conditional(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0], last = a[1];
  for (let q = 0; q < n; q++) {
    if (b[q] > 9) hi = b[q];
    last = b[q];
  }
  return (hi + 1) + "," + (hi < 12) + "," + b[hi + 1] + "," + (last + 1) + "," + b[last + 1];
}
function whileLoop(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0], q = 0;
  while (q < n) { hi = b[q + 1]; q++; }
  return (hi + 1) + "," + (hi < 5) + "," + b[hi + 1] + "," + q;
}
function counted(a: Uint16Array, b: Uint8Array, n: number): string {
  let j = a[1], s = 0;
  for (; j < n; j++) s += b[j];
  return (j + 1) + "," + (j < 5) + "," + (j | 0) + "," + b[j + 1] + "," + s;
}
function twice(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0], s = 0;
  for (let r = 0; r < 3; r++) {
    for (let q = 0; q < n; q++) hi = b[q + r];
    s += b[hi + 1] + (hi < 5 ? 100 : 0) + hi * 2;
  }
  return s + "," + hi;
}
function store(a: Uint16Array, b: Uint8Array, n: number): string {
  let hi = a[0];
  const c = new Uint8Array(32);
  for (let q = 0; q < n; q++) { hi = b[q + 1]; c[q] = hi; }
  c[hi + 1] = 77;
  c[hi] = hi + 3;
  return Array.from(c).join(".");
}
// A bulk `arr[j] += 1` stops at a string and the ordinary loop goes on there.
function resumed(arr: any[], start: Uint8Array, at: number): string {
  for (let j = start[at]; j < 11; j++) arr[j] = arr[j] + 1;
  return arr.join();
}
const a = new Uint16Array([500, 3, 7]), b = new Uint8Array(24);
for (let i = 0; i < 24; i++) b[i] = (i * 5 + 1) % 23;
for (const n of [0, 1, 3, 6, 17, 23, 24, 30])
  for (const f of [forLoop, downward, conditional, whileLoop, counted, twice, store]) out.push(f.name + " " + n + " " + f(a, b, n));
const starts = new Uint8Array([2, 9, 12, 5]);
for (const at of [0, 1, 3, 9])
  for (const odd of [0, "s", null, 1.5]) {
    const arr: any[] = Array.from({ length: 14 }, (_, i) => i * 3);
    arr[6] = odd;
    out.push("resumed " + at + " " + resumed(arr, starts, at));
  }
console.log(out.join("\n"));
