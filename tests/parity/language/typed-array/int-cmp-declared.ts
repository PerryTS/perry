// R-INT-CMP-U8: a compare of two declared typed-array reads (or one read and an integer) is an integer compare.
// Every operator, every integer kind, keys that hit and miss, and receivers the declaration lies about.
const KEYS = [0, 1, 3, 4, 7, -1, 1.5, NaN, Infinity, -0, 2 ** 31, 2 ** 32, 2 ** 32 - 1];
function bits(v: boolean[]): string { let s = ""; for (const b of v) s += b ? "1" : "0"; return s; }

function u8(a: Uint8Array, b: Uint8Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function i8(a: Int8Array, b: Int8Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function c8(a: Uint8ClampedArray, b: Uint8ClampedArray, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function i16(a: Int16Array, b: Int16Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function u16(a: Uint16Array, b: Uint16Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function i32(a: Int32Array, b: Int32Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function u32(a: Uint32Array, b: Uint32Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function f64(a: Float64Array, b: Float64Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
function buf(a: Buffer, b: Buffer, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
// Mixed kinds: a signed byte against an unsigned 32-bit element.
function mix(a: Int8Array, b: Uint32Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
// One read and an integer constant.
function konst(a: Int8Array, u: Uint8Array, w: Uint32Array, i: number): string {
  return bits([a[i] < 0, a[i] === -1, -1 >= a[i], u[i] === 255, u[i] < 256, 0 != u[i], w[i] > 2147483647, w[i] === 4294967295, w[i] < -1]);
}
// Sum and difference keys.
function sums(a: Uint8Array, b: Uint8Array, p: number, q: number, k: number): string {
  return bits([a[p + k] < b[q + k], a[p + k] === b[q + k], a[p - k] <= b[q - k], a[p + k + 1] !== b[q + k - 1], a[p + 1] > b[k - q]]);
}
function table(name: string, f: (i: number, j: number) => string): void {
  const rows: string[] = [];
  for (const i of KEYS) { let r = ""; for (const j of KEYS) r += f(i, j) + " "; rows.push(r); }
  console.log(name, rows.join("| "));
}
const A8 = new Uint8Array([5, 200, 5, 0, 255, 17, 17, 128]);
const B8 = new Uint8Array([5, 100, 250, 0, 1, 17, 18, 127]);
table("u8", (i, j) => u8(A8, B8, i, j));
const AI8 = new Int8Array([-1, 1, -128, 127, 0, -5, -5, 3]);
const BI8 = new Int8Array([1, -1, 127, -128, 0, -5, -4, 3]);
table("i8", (i, j) => i8(AI8, BI8, i, j));
table("c8", (i, j) => c8(new Uint8ClampedArray([0, 255, 300, -4, 1.5, 9, 9, 9]), new Uint8ClampedArray([255, 0, 7, 2, 2, 9, 8, 10]), i, j));
table("i16", (i, j) => i16(new Int16Array([-1, 1, -32768, 32767, 0, 300, 300, 3]), new Int16Array([1, -1, 32767, -32768, 0, 300, 301, 3]), i, j));
table("u16", (i, j) => u16(new Uint16Array([65535, 1, 32768, 32767, 0, 300, 300, 3]), new Uint16Array([1, 65535, 32767, 32768, 0, 300, 301, 3]), i, j));
table("i32", (i, j) => i32(new Int32Array([-1, 1, -2147483648, 2147483647, 0, 7, 7, 3]), new Int32Array([1, -1, 2147483647, -2147483648, 0, 7, 8, 3]), i, j));
table("u32", (i, j) => u32(new Uint32Array([4294967295, 1, 2147483648, 2147483647, 0, 7, 7, 3]), new Uint32Array([1, 4294967295, 2147483647, 2147483648, 0, 7, 8, 3]), i, j));
table("f64", (i, j) => f64(new Float64Array([1.5, NaN, -0, 0, Infinity, 7, 7, 3]), new Float64Array([1.25, NaN, 0, -0, -Infinity, 7, 8, 3]), i, j));
table("buf", (i, j) => buf(Buffer.from([5, 200, 5, 0, 255, 17, 17, 128]), Buffer.from([5, 100, 250, 0, 1, 17, 18, 127]), i, j));
table("mix", (i, j) => mix(AI8, new Uint32Array([4294967295, 1, 0, 127, 128, 251, 3, 4294967291]), i, j));
console.log("konst", KEYS.map((i) => konst(AI8, new Uint8Array([255, 0, 1, 254, 255, 0, 0, 0]), new Uint32Array([4294967295, 0, 2147483648, 2147483647, 1, 0, 0, 0]), i)).join(" "));
const SK = [0, 1, 2, 3, 7, 8, -1, 0.5, NaN];
console.log("sums", SK.map((p) => SK.map((k) => sums(A8, B8, p, 7 - p, k)).join(" ")).join(" | "));

// Receivers the declaration lies about (through `any`): each read is the complete [[Get]].
let gets = 0;
const spy = new Proxy([3, 1, 4, 1, 5, 9, 2, 6], { get(t, k, r) { gets++; return Reflect.get(t, k, r); } });
const getter = { get 0() { gets += 100; return 7; }, 1: "7", 3: 7n, 4: { valueOf() { gets += 1000; return 7; } }, 7: null };
const liars: [string, any][] = [
  ["f64", new Float64Array([1.5, -2.5, NaN, 7, 0.5, 1e300, -0, 255])],
  ["f32", new Float32Array([1.5, -2.5, NaN, 7, 0.5, 3, -0, 255])],
  ["i8", new Int8Array([-1, 1, -128, 127, 0, -5, -5, 3])],
  ["u32", new Uint32Array([4294967295, 1, 2147483648, 5, 0, 7, 7, 3])],
  ["big", new BigInt64Array([5n, 200n, -1n, 0n, 255n, 17n, 18n, 128n])],
  ["array", [5, "200", undefined, null, { valueOf() { return 255; } }, "x", 17.5, true]],
  ["string", "50123456"],
  ["proxy", spy],
  ["getter", getter],
  ["short", new Uint8Array([9])],
  ["empty", new Uint8Array(0)],
];
for (const [name, liar] of liars) {
  let left = "", right = "", both = "";
  for (const i of [0, 1, 2, 3, 4, 7, 8, -1, 1.5]) {
    try { left += u8(liar, B8, i, i) + " "; } catch (e) { left += (e as Error).constructor.name + " "; }
    try { right += u8(A8, liar, i, 7 - i) + " "; } catch (e) { right += (e as Error).constructor.name + " "; }
    try { both += u8(liar, liar, i, i) + i8(liar, liar, i, 1) + " "; } catch (e) { both += (e as Error).constructor.name + " "; }
  }
  console.log(name, left, "/", right, "/", both, gets);
}
for (const bad of [null, undefined, 7, Symbol.iterator] as any[]) {
  try { console.log(u8(bad, B8, 0, 0)); } catch (e) { console.log((e as Error).constructor.name); }
  try { console.log(u8(A8, bad, 0, 0)); } catch (e) { console.log((e as Error).constructor.name); }
}
// String and symbol keys through `any`, and expandos named like non-indexes.
(A8 as any)["-1"] = 77; (A8 as any)["1.5"] = 78; (A8 as any).x = 79;
const sym = Symbol("s"); (A8 as any)[sym] = 80;
for (const k of ["0", "1", "-1", "1.5", "x", "01", sym, 1.5, -1] as any[]) console.log(String(k), u8(A8, B8, k, 0), u8(B8, A8, 0, k), u8(A8, A8, k, k));
