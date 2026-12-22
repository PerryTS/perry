// R-U8-ARITH lane locals: `const` bindings of element arithmetic (reads,
// Math.abs, k * x, comparisons, ?:) feed integer stores. A read that misses
// (past the end, a negative index, a detached buffer) is `undefined`, NaN
// after an operator, and stores 0; comparisons with it are false, except
// `undefined === undefined`.
function paeth(out: Uint8Array, data: Uint8Array, prev: Uint8Array, bpp: number): number {
  let p = 0;
  for (let i = 0; i < data.length; i++) {
    const a = data[i - bpp];
    const b = prev[i];
    const c = prev[i - bpp];
    const pa = Math.abs(b - c);
    const pb = Math.abs(a - c);
    const pc = Math.abs(a + b - 2 * c);
    out[p++] = data[i] - (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
  }
  return p;
}

// The same row appended to a growing sink: the store's receiver is an
// unannotated local read from a field and the cursor is written back.
class Sink {
  buf: Uint8Array;
  len: number;
  constructor(n: number) {
    this.buf = new Uint8Array(n);
    this.len = 0;
  }
}
function paethInto(sink: Sink, data: Uint8Array, prev: Uint8Array, bpp: number): void {
  const buf = sink.buf;
  let p = sink.len;
  const len = data.length;
  for (let i = 0; i < bpp; i++) buf[p++] = data[i] - prev[i];
  for (let i = bpp; i < len; i++) {
    const a = data[i - bpp];
    const b = prev[i];
    const c = prev[i - bpp];
    const pa = Math.abs(b - c);
    const pb = Math.abs(a - c);
    const pc = Math.abs(a + b - 2 * c);
    buf[p++] = data[i] - (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
  }
  sink.len = p;
}

function average(out: Uint8Array, data: Uint8Array, prev: Uint8Array, bpp: number): void {
  for (let i = 0; i < data.length; i++) {
    const a = data[i - bpp];
    const b = prev[i];
    out[i] = data[i] - ((a + b) >> 1);
  }
}

// The value of the assignment is the stored expression's own value:
// `undefined` for a bare local that missed, NaN after arithmetic.
function values(out: Int16Array, src: Uint8Array, i: number, j: number): string {
  const x = src[i];
  const y = src[j];
  const pick = x < y ? x : y;
  const same = x === y ? 1 : 0;
  const differ = x !== y ? 1 : 0;
  const loose = x == y ? 1 : 0;
  const r1 = (out[0] = x);
  const r2 = (out[1] = pick);
  const r3 = (out[2] = x + y);
  const r4 = (out[3] = same + 2 * differ + 4 * loose);
  const r5 = (out[4] = Math.abs(x - y) * 3);
  const r6 = (out[5] = x >= y || y > 200 ? x - 1 : y);
  return [r1, r2, r3, r4, r5, r6].map((v) => String(v)).join(" ") + " | " + Array.from(out).join(",");
}

// Products that can be -0 stay Numbers; the assignment's value shows it.
function products(out: Int32Array, src: Int8Array, i: number): string {
  const x = src[i];
  const n = -3 * x;
  const z = 0 * x;
  const m = x * 5;
  const r1 = (out[0] = n);
  const r2 = (out[1] = z);
  const r3 = (out[2] = m);
  return [r1, r2, r3].map((v) => (Object.is(v, -0) ? "-0" : String(v))).join(" ") + " | " + Array.from(out).join(",");
}

// Math.abs at the int32 edge, on Int32 elements.
function edge(out: Int32Array, src: Int32Array, i: number): string {
  const x = src[i];
  const a = Math.abs(x);
  const r = (out[0] = a);
  out[1] = a - 1;
  return r + " | " + Array.from(out).join(",");
}

// A lane local that is also read outside a lane keeps its ordinary value.
function mixed(out: Uint8Array, src: Uint8Array, n: number): string {
  let total = 0;
  let text = "";
  for (let i = 0; i < n; i++) {
    const v = src[i];
    const d = v - 7;
    out[i] = d + v;
    total += v;
    text += String(d) + ";";
  }
  return total + " " + text + " | " + Array.from(out).join(",");
}

// A buffer detached between the declarations and the store.
function detached(out: Uint8Array, src: Uint8Array, kill: boolean): string {
  const a = src[1];
  const b = src[2];
  if (kill) structuredClone(src.buffer, { transfer: [src.buffer] });
  const c = src[1];
  const r1 = (out[0] = a + b);
  const r2 = (out[1] = c);
  const r3 = (out[2] = Math.abs(a - c));
  return r1 + " " + r2 + " " + r3 + " | " + Array.from(out).join(",") + " len=" + src.length;
}

function row(n: number, seed: number): Uint8Array {
  const r = new Uint8Array(n);
  for (let i = 0; i < n; i++) r[i] = (seed * (i + 3) * 37 + i * i) & 255;
  return r;
}

for (const bpp of [1, 3, 4]) {
  const data = row(16, 5 + bpp);
  const out = new Uint8Array(20);
  console.log("paeth", bpp, paeth(out, data, row(16, 11), bpp), Array.from(out).join(","));
  out.fill(0);
  // A previous row shorter than the data: its reads miss past the end.
  console.log("paeth short", bpp, paeth(out, data, row(9, 11), bpp), Array.from(out).join(","));
  out.fill(0);
  console.log("paeth empty", bpp, paeth(out, data, new Uint8Array(0), bpp), Array.from(out).join(","));
  // A view as the output and as the data.
  const wide = new Uint8Array(40);
  console.log("paeth view", bpp, paeth(wide.subarray(4, 14), data.subarray(2), row(16, 11), bpp), Array.from(wide).join(","));
  // Two rows into one sink, the second with a short previous row, then a
  // row that runs past the sink's end.
  const sink = new Sink(40);
  paethInto(sink, data, row(16, 11), bpp);
  paethInto(sink, data, row(9, 11), bpp);
  paethInto(sink, data, row(16, 7), bpp);
  console.log("paeth sink", bpp, sink.len, Array.from(sink.buf).join(","));
  out.fill(0);
  average(out, data, row(12, 3), bpp);
  console.log("average", bpp, Array.from(out).join(","));
}

const src = new Uint8Array([9, 250, 9, 0, 255]);
for (const [i, j] of [[0, 1], [1, 0], [0, 2], [3, 4], [0, 7], [7, 0], [7, 8], [-1, 0], [1.5, 1]]) {
  console.log("values", i, j, values(new Int16Array(6), src, i, j));
}

const signed = new Int8Array([0, 5, -7, 127, -128]);
for (const i of [0, 1, 2, 3, 4, 9]) console.log("products", i, products(new Int32Array(3), signed, i));

const ints = new Int32Array([-2147483648, 2147483647, -5, 0]);
for (const i of [0, 1, 2, 3, 4]) console.log("edge", i, edge(new Int32Array(2), ints, i));

console.log("mixed", mixed(new Uint8Array(6), row(4, 2), 6));
console.log("detached", detached(new Uint8Array(3), new Uint8Array([1, 2, 3]), false));
console.log("detached", detached(new Uint8Array(3), new Uint8Array([1, 2, 3]), true));
