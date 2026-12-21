// R-TA-SITE-NULLISH: element reads, writes and updates whose receiver is one
// typed-array kind or `null` / `undefined`. The typed array takes the inline
// element path; `null` and `undefined` throw the TypeError, and nothing after
// the throwing access runs.
const rows: Int32Array[][] = [];
for (let i = 0; i < 4; i++) {
  const r: Int32Array[] = [];
  for (let j = 0; j < 4; j++) r.push(new Int32Array(64));
  rows.push(r);
}
const qts: Int32Array[] = [new Int32Array(64)];
for (let i = 0; i < 64; i++) qts[0][i] = (i % 7) + 1;
// Holes at 1 and 3.
const holey: Float64Array[] = new Array(4);
holey[0] = new Float64Array(8);
holey[2] = new Float64Array(8);

function dequant(zz: any, qt: any, out: Int32Array): void {
  for (let i = 0; i < 64; i++) out[i] = zz[i] * qt[i];
}
function fillF64(line: any, n: number): void {
  for (let i = 0; i < n; i++) line[i] = i * 1.5;
}
function readF64(a: any, i: number): number {
  return a[i];
}
function readI32(a: any, i: number): number {
  return a[i];
}
function bumpF64(a: any, i: number): number {
  a[i]++;
  a[i] += 2;
  return a[i];
}
function nullOr(k: number): Uint8Array | null {
  return k > 2 ? null : new Uint8Array(4);
}
function readU8(a: any, i: number): number {
  return a[i];
}
function writeU8(a: any, i: number, v: number): void {
  a[i] = v;
}

function writeU8From(a: any, i: number, f: () => number): void {
  a[i] = f();
}

function attempt(label: string, f: () => unknown): void {
  let after = false;
  try {
    f();
    after = true;
  } catch (e) {
    console.log(label, e instanceof TypeError, (e as Error).message);
  }
  console.log(label, "completed", after);
}

// Owners only on these calls.
const out = new Int32Array(64);
let s = 0;
for (let r = 0; r < 4; r++) {
  for (let c = 0; c < 4; c++) {
    rows[r][c][5] = r * 4 + c;
    rows[r][c][63] = r - c;
    dequant(rows[r][c], qts[0], out);
    s += out[5] + out[63];
  }
}
console.log("dequant", s);
fillF64(holey[0], 8);
fillF64(holey[2], 8);
console.log("f64", readF64(holey[0], 3), readF64(holey[2], 7), bumpF64(holey[0], 1));
console.log("i32", readI32(rows[3][2], 5), readI32(rows[1][1], 70));
const u = nullOr(1);
writeU8(u, 2, 300);
console.log("u8", readU8(u, 2), readU8(nullOr(0), 0));

// The nullish values really arrive.
attempt("read undefined (inner out of bounds)", () => readI32(rows[1][7], 0));
attempt("read undefined (hole)", () => readF64(holey[1], 2));
attempt("write undefined (hole)", () => fillF64(holey[3], 3));
attempt("update undefined (hole)", () => bumpF64(holey[1], 0));
attempt("read null", () => readU8(nullOr(5), 1));
attempt("write null", () => writeU8(nullOr(9), 0, 1));
// The right side runs before the store throws (PutValue after evaluation).
attempt("write null, value first", () =>
  writeU8From(nullOr(7), 0, () => {
    console.log("value evaluated");
    return 1;
  }),
);
writeU8From(u, 3, () => 77);
console.log("u8 from", readU8(u, 3));
attempt("loop zz undefined", () => dequant(rows[2][9], qts[0], out));
attempt("loop qt undefined", () => dequant(rows[2][1], qts[3], out));
// A loop that reads owners until a hole arrives: the reads before it ran.
attempt("partial loop", () => {
  let t = 0;
  for (let k = 0; k < 4; k++) {
    t += readF64(holey[k], 3);
    console.log("partial", k, t);
  }
});
console.log("end", out[5], out[63]);

// One call of the writer passes an object whose `bytes` is undefined: that
// copy of the site always throws, the other keeps the owner's kind.
class Sink {
  bytes: Uint8Array;
  n = 0;
  constructor(size?: number) {
    this.bytes = new Uint8Array(size as any);
  }
}
class Counter {
  n = 0;
}
function emit(sink: any, count: number): void {
  const bytes = sink.bytes;
  for (let i = 0; i < count; i++) {
    sink.n++;
    bytes[i] = i + 250;
  }
}
const sink = new Sink(6);
const none = new Sink();
const counter = new Counter();
attempt("sink", () => emit(sink, 8));
attempt("empty sink", () => emit(none, 8));
attempt("counter", () => emit(counter, 8));
attempt("counter, no store", () => emit(counter, 0));
console.log(sink.bytes.join(), sink.n, none.bytes.length, none.n, counter.n);
