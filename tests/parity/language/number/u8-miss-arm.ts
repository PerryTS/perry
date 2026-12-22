// R-U8-ARITH, the miss arm of a one-statement lane: a store statement of
// element arithmetic (`buf[p++] = data[i] - data[i - bpp]`) whose read
// misses (a negative index, past the end, a detached buffer) finishes in
// the read's own exit: the reads before it keep their values, the reads
// after it run once, NaN or undefined is stored as 0, and the store's key
// is the one the statement evaluated.
class Sink {
  buf: Uint8Array;
  len: number;
  constructor(n: number) {
    this.buf = new Uint8Array(n);
    this.len = 0;
  }
}

function row(n: number, seed: number): Uint8Array {
  const r = new Uint8Array(n);
  for (let i = 0; i < n; i++) r[i] = (seed * (i + 3) * 37 + i * i + 1) & 255;
  return r;
}

// The second read misses for i < bpp; both miss past the end of data.
function sub(sink: Sink, data: Uint8Array, bpp: number, n: number): void {
  const buf = sink.buf;
  let p = sink.len;
  for (let i = 0; i < n; i++) buf[p++] = data[i] - data[i - bpp];
  sink.len = p;
}

// The second read misses on a short previous row, the first on short data.
function up(sink: Sink, data: Uint8Array, prev: Uint8Array, n: number): void {
  const buf = sink.buf;
  let p = sink.len;
  for (let i = 0; i < n; i++) buf[p++] = data[i] - prev[i];
  sink.len = p;
}

// Three reads: the miss is the first, the middle or the last one.
function average(sink: Sink, data: Uint8Array, prev: Uint8Array, bpp: number, n: number): void {
  const buf = sink.buf;
  let p = sink.len;
  for (let i = 0; i < n; i++) buf[p++] = data[i] - ((data[i - bpp] + prev[i]) >> 1);
  sink.len = p;
}

// Other operators and kinds; the key is the loop counter.
function mixed(out: Int16Array, a: Int8Array, b: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) out[i] = Math.abs(a[i] - b[i + 1]) + 3 * a[i + 2] - (b[i - 1] ^ 5);
}
function bits(out: Uint8Array, a: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) out[i] = (a[i] | 1) + (a[i + 3] & 0x7f) + 1;
}

// A store past the end of the target, with and without a missed read.
function past(out: Uint8Array, a: Uint8Array, n: number): number {
  let p = 0;
  for (let i = 0; i < n; i++) out[p++] = a[i] - a[i - 1];
  return p;
}

// The buffer of one operand is detached between two statements of the loop:
// every later read of it misses, and the reads of the other operand go on.
function detach(out: Uint8Array, a: Uint8Array, b: Uint8Array, at: number, which: number): number {
  let p = 0;
  for (let i = 0; i < a.length; i++) {
    if (i === at) {
      const gone = which === 0 ? a : b;
      structuredClone(gone.buffer, { transfer: [gone.buffer] });
    }
    out[p++] = a[i] - b[i];
    out[p++] = b[i] + a[i] + 1;
  }
  return p;
}

// The target itself is detached: the store's own exit drops the value.
function detachTarget(out: Uint8Array, a: Uint8Array, at: number): string {
  let p = 0;
  for (let i = 0; i < 6; i++) {
    if (i === at) structuredClone(out.buffer, { transfer: [out.buffer] });
    out[p++] = a[i] - a[i - 2];
  }
  return p + " len=" + out.length;
}

function show(tag: string, bytes: ArrayLike<number>, ...rest: unknown[]): void {
  console.log(tag, Array.from(bytes).join(","), ...rest);
}

for (const bpp of [1, 3, 4]) {
  const data = row(12, 5 + bpp);
  const s = new Sink(64);
  sub(s, data, bpp, 12);
  sub(s, data, bpp, 15);
  show("sub " + bpp, s.buf, s.len);
  const u = new Sink(64);
  up(u, data, row(12, 2), 12);
  up(u, data, row(7, 9), 12);
  up(u, row(5, 2), row(12, 9), 12);
  up(u, row(5, 2), row(3, 9), 8);
  up(u, data, new Uint8Array(0), 4);
  show("up " + bpp, u.buf, u.len);
  const a = new Sink(64);
  average(a, data, row(12, 9), bpp, 12);
  average(a, data, row(6, 9), bpp, 12);
  average(a, row(4, 2), row(12, 9), bpp, 9);
  average(a, row(4, 2), row(2, 9), bpp, 9);
  show("average " + bpp, a.buf, a.len);
  // A sink too small for the rows: stores past its end are dropped.
  const small = new Sink(10);
  sub(small, data, bpp, 12);
  up(small, data, row(3, 1), 6);
  show("small " + bpp, small.buf, small.len);
}

const signed = new Int8Array([-128, 127, -1, 0, 5, -77, 100, 3]);
const wide = new Int16Array(10);
mixed(wide, signed, row(8, 4), 10);
show("mixed", wide);
const packed = new Uint8Array(9);
bits(packed, row(8, 6), 9);
show("bits", packed);

const tiny = new Uint8Array(3);
console.log("past", past(tiny, row(6, 3), 6), Array.from(tiny).join(","));
console.log("past", past(tiny, row(2, 3), 6), Array.from(tiny).join(","));

for (const which of [0, 1]) {
  for (const at of [0, 2, 9]) {
    const out = new Uint8Array(10);
    const n = detach(out, row(5, 7), row(5, 8), at, which);
    show("detach " + which + " " + at, out, n);
  }
}
console.log("detach target", detachTarget(new Uint8Array(6), row(6, 4), 3));
console.log("detach target", detachTarget(new Uint8Array(6), row(6, 4), 0));

// A miss on every iteration: the second read each time, the first one each
// time, then both; allocation runs between the rounds.
function everyMiss(out: Uint8Array, a: Uint8Array, far: number, n: number): number {
  let p = 0;
  for (let i = 0; i < n; i++) out[p++] = a[i] - a[i + far];
  for (let i = 0; i < n; i++) out[p++] = a[i + far] + a[i];
  for (let i = 0; i < n; i++) out[p++] = (a[i - far] ^ 3) - (a[i + far] | 1);
  return p;
}

// The receiver is a field read: the store's operand group holds it across
// the value, and the exit's own store reads it from there.
function field(sink: Sink, a: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) sink.buf[i] = a[i] - a[i - 1];
}

{
  const big = row(4000, 11);
  const out = new Uint8Array(12000);
  const keep: number[][] = [];
  let sum = 0;
  for (let round = 0; round < 6; round++) {
    keep.push([round, round + 1]);
    const n = everyMiss(out, big, 5000, 4000);
    for (let i = 0; i < n; i += 97) sum = (sum * 31 + out[i]) >>> 0;
  }
  console.log("every miss", sum, keep.length);
  const f = new Sink(16);
  field(f, row(16, 5), 16);
  show("field", f.buf, 16);
}
