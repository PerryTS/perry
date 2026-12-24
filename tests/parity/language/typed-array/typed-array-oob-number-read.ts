// R-OOB-NAN: an element read consumed by `+` or `< <= > >=` (or - * / %)
// is read as a number, NaN out of bounds; every other consumer still sees
// `undefined`. Every integer kind (and the float kinds), in range, out of
// range, negative, fractional and NaN keys, a detached buffer, and lying
// receivers whose elements are strings or objects.

function show(v: unknown): string {
  if (typeof v === "number" && Object.is(v, -0)) return "-0";
  if (typeof v === "string") return JSON.stringify(v);
  return String(v);
}

const keys: number[] = [0, 1, 3, 4, 100, -1, 1.5, NaN, -0, 4294967296];

function numeric8(h: Int8Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericU8(h: Uint8Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericC8(h: Uint8ClampedArray, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numeric16(h: Int16Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericU16(h: Uint16Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numeric32(h: Int32Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericU32(h: Uint32Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericF32(h: Float32Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericF64(h: Float64Array, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}
function numericBuf(h: Buffer, i: number, j: number, x: number): string {
  return [h[i] + h[j], h[i] + 1, 2 + h[j], h[i] + x, h[i] - 1, h[i] * 2, h[i] / 2, h[i] % 3,
    h[i] < h[j], h[i] <= 5, 5 > h[i], h[i] >= h[j], h[i] < x, x >= h[j]].map(show).join(",");
}

function f(v: unknown): string {
  return typeof v;
}
// Consumers that must keep `undefined`.
function keepU8(h: Uint8Array, i: number): string {
  const o: { v: unknown } = { v: 1 };
  o.v = h[i];
  return [h[i] + "", "" + h[i], h[i] === undefined, h[i] == null, typeof h[i], [h[i]].length,
    show([h[i]][0]), f(h[i]), String(h[i]), show(o.v), `${h[i]}`].map(show).join(",");
}
function keep32(h: Int32Array, i: number): string {
  return [h[i] + "", h[i] === undefined, typeof h[i], show([h[i]][0]), f(h[i]), `${h[i]}`].map(show).join(",");
}

const data: number[] = [7, -3, 200, 5];
const all: [string, (i: number, j: number) => string][] = [
  ["i8", (i, j) => numeric8(Int8Array.from(data), i, j, 2.5)],
  ["u8", (i, j) => numericU8(Uint8Array.from(data), i, j, 2.5)],
  ["c8", (i, j) => numericC8(Uint8ClampedArray.from(data), i, j, 2.5)],
  ["i16", (i, j) => numeric16(Int16Array.from(data), i, j, 2.5)],
  ["u16", (i, j) => numericU16(Uint16Array.from(data), i, j, 2.5)],
  ["i32", (i, j) => numeric32(Int32Array.from(data), i, j, 2.5)],
  ["u32", (i, j) => numericU32(Uint32Array.from(data), i, j, 2.5)],
  ["f32", (i, j) => numericF32(Float32Array.from(data), i, j, 2.5)],
  ["f64", (i, j) => numericF64(Float64Array.from(data), i, j, 2.5)],
  ["buf", (i, j) => numericBuf(Buffer.from([7, 253, 200, 5]), i, j, 2.5)],
];
for (const [name, run] of all) {
  for (const i of keys) {
    console.log(name, show(i), run(i, 3), "|", run(2, i));
  }
}
for (const i of keys) {
  console.log("keep", show(i), keepU8(Uint8Array.from(data), i), "|", keep32(Int32Array.from(data), i));
}

// Loops: a sum and a compare running past the end (the hoisted receiver path).
function sumPast(h: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s + h[i];
  return s;
}
function countLess(h: Uint32Array, g: Uint32Array, n: number): number {
  let c = 0;
  for (let i = 0; i < n; i++) if (h[i] < g[i + 1]) c++;
  return c;
}
function countGe(h: Int16Array, n: number): number {
  let c = 0;
  for (let i = 0; i < n; i++) if (h[i] >= h[n - 1 - i]) c++;
  return c;
}
const u8 = Uint8Array.from([1, 2, 3, 4]);
const u32a = Uint32Array.from([1, 5, 2, 8]);
const u32b = Uint32Array.from([0, 3, 9, 1]);
const i16 = Int16Array.from([4, -2, 9, 0, 3]);
console.log("loop", show(sumPast(u8, 4)), show(sumPast(u8, 5)), countLess(u32a, u32b, 3), countLess(u32a, u32b, 4),
  countGe(i16, 5), countGe(i16, 7));

// A module-const table read inside a function, past its end.
const table = Uint16Array.from([10, 20, 30]);
function tableCost(i: number, base: number): number {
  return table[i] + base;
}
console.log("table", show(tableCost(1, 1)), show(tableCost(3, 1)), show(tableCost(-1, 1)));

// A class field typed array (declared kind through the field).
class Holder {
  w: Int32Array = Int32Array.from([3, 1, 4]);
  sum(i: number, j: number): number {
    return this.w[i] + this.w[j];
  }
  less(i: number, j: number): boolean {
    return this.w[i] < this.w[j];
  }
}
const hold = new Holder();
console.log("field", show(hold.sum(0, 2)), show(hold.sum(0, 3)), hold.less(1, 2), hold.less(1, 5), hold.less(5, 1));

// A detached buffer: every key is out of range.
const ab = new ArrayBuffer(4);
const view = new Uint8Array(ab);
view[0] = 9;
if (typeof (ab as any).transfer === "function") (ab as any).transfer();
console.log("detached", view.length, show(sumPast(view, 2)), numericU8(view, 0, 1, 2.5), keepU8(view, 0));

// Lying receivers: the declared kind is wrong, so the reads are the complete
// [[Get]] and `+` / `<` must keep their generic meaning.
const strs = ["a", "b", "10", "9"] as any;
const objs = [{ valueOf: () => 4 }, { toString: () => "z" }, 1, undefined] as any;
console.log("lie-str", numericU8(strs, 0, 1, 2.5), "|", numeric32(strs, 2, 3, 2.5), "|", keepU8(strs, 0));
console.log("lie-obj", numericU8(objs, 0, 2, 2.5), "|", numericF64(objs, 1, 2, 2.5), "|", numeric16(objs, 3, 0, 2.5));
console.log("lie-big", (() => { try { return numeric32([1n, 2n] as any, 0, 1, 2.5); } catch (e) { return (e as Error).constructor.name; } })());
const mixed = [new Uint8Array([1, 2]), new Float64Array([0.5, NaN])];
console.log("other-kind", numericU8(mixed[1] as any, 0, 1, 2.5), "|", numericF64(mixed[0] as any, 1, 2, 2.5));
