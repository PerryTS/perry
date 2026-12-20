// R-KEY-INTEGRAL: a typed-array key that is a Number the facts prove an
// integer of any magnitude (a cursor seeded from a field and written back)
// is a valid index exactly when it is an integer below the length. Past
// 2^31, 2^32 and 2^53, and below 0, every access misses; a field that also
// holds 1.5, NaN, -0 and Infinity keeps the Number key.
class Cur {
  buf: Uint8Array;
  len: number;
  odd: number;
  constructor(buf: Uint8Array) {
    this.buf = buf;
    this.len = 0;
    this.odd = 0;
  }
}

function fill(c: Cur, n: number, seed: number): void {
  const buf = c.buf;
  let p = c.len;
  for (let i = 0; i < n; i++) buf[p++] = seed + i;
  c.len = p;
}

function probe(c: Cur): string {
  const buf = c.buf;
  let p = c.len;
  const a = buf[p];
  buf[p] = 201;
  const b = buf[p++];
  buf[p++] = 202;
  const d = buf[++p];
  buf[++p] = 203;
  const e = buf[p];
  c.len = p;
  return a + "," + b + "," + d + "," + e + " p=" + p;
}

function advance(c: Cur, step: number, times: number): void {
  let p = c.len;
  for (let i = 0; i < times; i++) p += step;
  c.len = p;
}

function back(c: Cur, step: number, times: number): void {
  let p = c.len;
  for (let i = 0; i < times; i++) p -= step;
  c.len = p;
}

function show(tag: string, c: Cur): void {
  console.log(tag, c.len, Object.is(c.len, -0), Array.from(c.buf).join(","), Object.keys(c.buf).length);
}

// 1. The ByteBuffer shape: in range, then past the end.
const c1 = new Cur(new Uint8Array(12));
fill(c1, 5, 10);
show("fill", c1);
console.log(probe(c1));
show("probe", c1);
fill(c1, 6, 50);
show("past", c1);
console.log(probe(c1));

// 2. The cursor at 2^31, 2^32 - 1, 2^32, 2^53 - 1, 2^53, 2^53 + 2 and beyond.
const marks: [string, number, number][] = [
  ["2^31", 2147483648 - 9, 1],
  ["2^32-1", 2147483647, 1],
  ["2^32", 1, 1],
  ["2^52", 4503599627370496 - 4294967296, 1],
  ["2^53-1", 4503599627370495, 1],
  ["2^53", 1, 1],
  ["2^53+2", 2, 1],
  ["2^54", 4503599627370496, 2],
  ["2^63", 4503599627370496, 2046],
  ["2^64", 9223372036854775808, 1],
  ["1e300", 1e300, 1],
];
const c2 = new Cur(new Uint8Array(6));
fill(c2, 9, 1);
for (const [name, step, times] of marks) {
  advance(c2, step, times);
  const before = c2.len;
  const r = probe(c2);
  console.log(name, before, r, c2.len - before);
  fill(c2, 1, 99);
}
show("big", c2);

// 3. A negative cursor.
const c3 = new Cur(new Uint8Array(4));
fill(c3, 2, 7);
back(c3, 3, 1);
console.log("neg", c3.len, probe(c3));
back(c3, 9007199254740992, 2);
console.log("neg2^54", c3.len, probe(c3));
show("neg", c3);

// 4. A field written with non-integers elsewhere: the Number key.
function setOdd(c: Cur, v: number): void {
  c.odd = v;
}
function viaOdd(c: Cur): string {
  const buf = c.buf;
  let q = c.odd;
  const a = buf[q];
  buf[q] = 77;
  const b = buf[q++];
  buf[q] = 78;
  return a + "," + b + " q=" + q + " " + Object.is(q, -0) + " " + Array.from(buf).join(",");
}
const c4 = new Cur(new Uint8Array(3));
for (const v of [0, 1.5, NaN, -0, Infinity, -Infinity, 2, 0.5, -1, 1e21, 2 ** 53]) {
  setOdd(c4, v);
  console.log("odd", v, viaOdd(c4), Object.keys(c4.buf).join("|"));
}

// 5. Other kinds, a view, a resizable and a detached buffer.
function kinds(i32: Int32Array, f64: Float64Array, u8c: Uint8ClampedArray, c: Cur): string {
  let p = c.len;
  i32[p++] = -5;
  f64[p++] = 1.25;
  u8c[p++] = 300;
  const r = i32[p] + "," + f64[p - 2] + "," + u8c[p - 1] + "," + f64[p];
  c.len = p;
  return r;
}
const c5 = new Cur(new Uint8Array(1));
const i32 = new Int32Array(3);
const f64 = new Float64Array(3);
const u8c = new Uint8ClampedArray(3);
console.log(kinds(i32, f64, u8c, c5), kinds(i32, f64, u8c, c5), c5.len);
console.log(Array.from(i32).join(","), Array.from(f64).join(","), Array.from(u8c).join(","));

const whole = new Uint8Array(10);
const c6 = new Cur(whole.subarray(2, 6));
fill(c6, 7, 30);
show("view", c6);
console.log(Array.from(whole).join(","), probe(c6));

const rab = new ArrayBuffer(8, { maxByteLength: 16 });
const c7 = new Cur(new Uint8Array(rab));
fill(c7, 3, 60);
rab.resize(4);
fill(c7, 3, 70);
show("shrunk", c7);
rab.resize(12);
fill(c7, 3, 80);
show("grown", c7);
console.log(probe(c7));

const ab = new ArrayBuffer(8);
const c8 = new Cur(new Uint8Array(ab));
fill(c8, 2, 90);
const moved = ab.transfer();
fill(c8, 2, 95);
console.log("detached", c8.len, c8.buf.length, probe(c8), new Uint8Array(moved).join(","));

// 6. A buffer that is only ever a fresh Uint8Array (the proven-owner store
// loop), its cursor pushed past the end, past 2^32 and past 2^53.
class Own {
  buf: Uint8Array;
  len: number;
  constructor(n: number) {
    this.buf = new Uint8Array(n);
    this.len = 0;
  }
  put(n: number, seed: number): number {
    const buf = this.buf;
    let p = this.len;
    let seen = 0;
    for (let i = 0; i < n; i++) {
      if (buf[p] === undefined) seen++;
      buf[p++] = seed + i;
    }
    this.len = p;
    return seen;
  }
  skip(step: number): void {
    let p = this.len;
    p += step;
    this.len = p;
  }
}
const o = new Own(8);
console.log(o.put(5, 1), o.put(5, 100), o.len, Array.from(o.buf).join(","));
for (const step of [4294967286, 9007199254740992 - 4294967301, 5, 4503599627370496]) {
  o.skip(step);
  const at = o.len;
  console.log(at, o.put(3, 200), o.len, o.len - at, Array.from(o.buf).join(","), Object.keys(o.buf).length);
}
