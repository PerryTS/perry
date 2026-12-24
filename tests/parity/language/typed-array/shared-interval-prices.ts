// Bounds and partners that an integer loop variable meets: elements, fractions,
// -0, NaN, `undefined` and numbers past 2^31 and 2^53 through one function.

const show = (n: string, v: any) => console.log(n, Object.is(v, -0) ? "-0" : String(v));
function search(a: any, g: number, k: number): number {
  let lo = 0, hi = a[g + 1];
  while (lo < hi) { const m = (lo + hi) >>> 1; if (a[g + 2 + m] < k) lo = m + 1; else hi = m; }
  return lo + hi;
}
function sum(a: any, g: number, x: number): number { let hi = a[g + 1]; let s = 0; for (let i = 0; i < 4; i++) s = hi + x; return s; }
function mul(a: any, g: number, x: number): number { let hi = a[g + 1]; let s = 0; for (let i = 0; i < 4; i++) s = hi * x; return s; }
function copy(a: any, g: number): number { let hi = a[g + 1]; let x = 0; for (let i = 0; i < 4; i++) x = hi; return x; }
function id(v: number): number { return v; }
function pass(a: any, g: number): number { let hi = a[g + 1]; let r = 0; for (let i = 0; i < 4; i++) r = id(hi); return r; }
function ret(a: any, g: number): number { let hi = a[g + 1]; for (let i = 0; i < 2; i++) { if (i > hi) return i; } return hi; }
function mixed(a: any, g: number): string { let hi = a[g + 1]; let lo = 0; let n = 0; while (lo < hi && n < 9) { lo = lo + 1; n = n + 1; hi = hi - 1; } return lo + "/" + hi + "/" + n; }
const small = new Uint32Array([0, 5, 1, 2, 3, 4, 5, 6]);
const big = new Uint32Array([0, 4294967295, 1, 2, 3, 4]);
const others: [string, any][] = [
  ["small", small], ["big", big], ["int32", new Int32Array([0, -2147483648, 1, 2])],
  ["fraction", [0, 2.5, 1, 2, 3, 4]], ["minus0", [0, -0, 1, 2]], ["2^31+", [0, 2147483649.5, 1, 2]],
  ["2^53", [0, 9007199254740993, 1, 2]], ["nan", [0, NaN, 1]], ["missing", new Uint32Array(1)], ["float", new Float64Array([0, -0, 7.25, 3])],
];
for (const [n, a] of others) {
  if (n !== "big" && n !== "2^31+" && n !== "2^53") show(n + " search", search(a, 0, 3));
  for (const x of [0, -1, 3, 0.5, 4294967295, -0, 9007199254740991]) { show(n + " sum " + x, sum(a, 0, x)); show(n + " mul " + x, mul(a, 0, x)); }
  show(n + " copy", copy(a, 0)); show(n + " pass", pass(a, 0)); show(n + " ret", ret(a, 0)); console.log(n, "mixed", mixed(a, 0));
}

// The same with arrays the function's callers make: the bound's interval is
// known from the element kind, and a read past the end is `undefined`.
function walk(a: any, g: number, x: number): number {
  let lo = 0, hi = a[g + 1];
  while (lo < hi) { lo = lo + 1; }
  let y = lo;
  for (let i = 0; i < 3; i++) y = hi;
  return lo * 1000 + y + x;
}
function fromUint32(v: number): number { const a = new Uint32Array(9); a[1] = v; return walk(a, 0, 0); }
function fromUint8(v: number): number { const a = new Uint8Array(9); a[1] = v; return walk(a, 0, 1); }
function fromShort(): number { const a = new Uint32Array(1); return walk(a, 0, 2); }
for (const v of [0, 1, 7, 255, 256, 300, -1.5, 2.5, NaN]) {
  if (v >= 0) show("uint32 " + v, fromUint32(v));
  show("uint8 " + v, fromUint8(v));
}
show("past the end", fromShort());
