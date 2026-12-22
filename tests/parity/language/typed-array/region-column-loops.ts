// Filters and sums over rows of a typed array: an integer sum that is exact,
// one that would round, one with a fraction, `var` bindings read after the
// loop, and an index whose invariant part is only whole when added up.
function show(v: any): string {
  return typeof v === "number" && v === 0 && 1 / v < 0 ? "-0" : String(v);
}
function filter(col: Uint32Array, n: number, t: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const base = (i & 3) << 4;
    let acc = 0;
    for (let j = 0; j < 16; j++) {
      const v = col[base + j];
      if (v > t) acc += v;
    }
    s += acc;
  }
  return s;
}
function squares(col: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    let acc = 0;
    for (let j = 0; j < 16; j++) acc += col[i * 16 + j] * col[i * 16 + j];
    s += acc;
  }
  return s;
}
function halves(col: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    let acc = 0;
    for (let j = 0; j < 16; j++) acc += col[i * 16 + j] * 0.5;
    s += acc;
  }
  return s;
}
function negative(col: Int32Array, n: number): number {
  let s = -0;
  for (let i = 0; i < n; i++) {
    let acc = 0;
    for (let j = 0; j < 4; j++) {
      const v = col[i * 4 + j];
      if (v < 0) acc -= v;
    }
    s = s - acc;
  }
  return s;
}
function between(a: Uint32Array, n: number, x: number, y: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[i + (x + y)];
  return s;
}
function lastVar(a: Uint32Array, n: number): any {
  let s = 0;
  for (let i = 0; i < n; i++) {
    var v = a[i];
    s += v;
  }
  return v;
}

function varCounter(a: Uint32Array, n: number): any {
  let s = 0;
  for (let i = 0; i < n; i++) {
    var acc = 0;
    for (var j = 0; j < 16; j++) acc += a[i * 16 + j];
    s += acc;
  }
  return s + ":" + acc + ":" + j;
}
function varCounterRead(a: Uint32Array, n: number): any {
  let s = 0;
  for (let i = 0; i < n; i++) {
    for (var j = 0; j < 4; j++) s += a[i * 4 + j];
    s += j;
  }
  return s + ":" + j;
}

const col = new Uint32Array(64);
for (let i = 0; i < 64; i++) col[i] = (i * 2654435761) >>> 0;
for (const t of [0, -1, 2048, 2147483648.5, 4294967295, 1e300, NaN, Infinity, -Infinity])
  console.log("filter", t, show(filter(col, 4, t)));
console.log("filter past the end", show(filter(col.subarray(0, 40), 4, 0)));
console.log("squares", show(squares(col, 4)), show(squares(col, 5)));
console.log("halves", show(halves(col, 4)), show(halves(col, 5)));
const ints = new Int32Array([-1, 2, -2147483648, 0, -2147483648, -2147483648, 5, -7]);
console.log("negative", show(negative(ints, 2)), show(negative(ints, 0)), show(negative(ints, 3)));
console.log("between", between(col, 4, 0.5, 0.5), between(col, 4, 1, 2), between(col, 4, 0.25, 0.5), between(col, 4, -1, 0));
console.log("var", lastVar(col, 5), lastVar(col, 0), lastVar(col, 65));
console.log("var counter", varCounter(col, 3), varCounter(col, 0), varCounterRead(col, 5), varCounterRead(col, 0));

// The same loops on views, a shared buffer, a shrunk buffer and a detached one.
const ab = new ArrayBuffer(512, { maxByteLength: 1024 });
const tracking = new Uint32Array(ab, 16);
tracking.set(col);
console.log("tracking", show(filter(tracking, 4, 7)));
ab.resize(64);
console.log("shrunk", show(filter(tracking, 4, 7)), tracking.length);
ab.resize(8);
console.log("out of bounds", show(filter(tracking, 4, 7)), tracking.length);
const shared = new Uint32Array(new SharedArrayBuffer(256));
shared.set(col);
console.log("shared", show(filter(shared, 4, 7)));
const gone = new Uint32Array(col);
structuredClone(gone.buffer, { transfer: [gone.buffer] });
console.log("detached", show(filter(gone, 4, 7)), lastVar(gone, 3));
