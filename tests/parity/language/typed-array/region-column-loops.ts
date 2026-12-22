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

function varNest(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    for (var j = 0; j < 8; j++) {
      var v = a[i * 8 + j];
      s += v;
    }
  }
  return s + ":" + i + ":" + j + ":" + v;
}
function varShared(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    for (var j = 0; j < 4; j++) s += a[i + j];
    for (var j = 0; j < 4; j++) s = (s ^ a[i * 2 + j]) >>> 0;
  }
  for (var j = 0; j < 3; j++) s += a[j];
  return s + ":" + i + ":" + j;
}
function varTwoBounds(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    for (var j = 0; j < 8; j++) s += a[i + j];
    for (var j = 0; j < 4; j++) s += a[i + j];
  }
  return s + ":" + j;
}
function varThree(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++)
    for (var j = 0; j < 4; j++) for (var k = 0; k < 2; k++) s += a[8 * i + 2 * j + k];
  return s + ":" + i + ":" + j + ":" + k;
}
function varNever(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    for (var k = 0; k < 0; k++) for (var j = 0; j < 4; j++) s += a[j];
    s += a[i];
  }
  return s + ":" + i + ":" + j + ":" + k;
}
function varBefore(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    s += j === undefined ? 1000 : j;
    for (var j = 0; j < 4; j++) s += a[i + j];
  }
  return s + ":" + j;
}
function varRow(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    for (var j = 0; j < 4; j++) s += a[i + j];
    for (var k = 0; k < 4; k++) {
      var j = a[k] & 7;
      s += a[j];
    }
  }
  return s + ":" + j;
}
function varCaptured(a: Uint32Array, n: number): any {
  let s = 0;
  const seen: any[] = [];
  for (var i = 0; i < n; i++) {
    for (var j = 0; j < 4; j++) s += a[i + j];
    seen.push(() => j);
  }
  return s + ":" + seen.map((f) => f()).join();
}
function varFrom(a: Uint32Array, from: any, n: any): any {
  let s = -0;
  for (var i = from; i < n; i++) {
    s += i;
    s += a[i] - a[i];
  }
  return show(s) + ":" + show(i);
}
function varDown(a: Uint32Array, from: any, n: any): any {
  let s = 0;
  for (var i = from; i > n; i--) s = s * 3 + a[i];
  return s + ":" + show(i);
}
function varFilter(a: Uint32Array, n: number): any {
  var s = 0;
  for (var i = 0; i < n; i++) {
    var base = i * 8;
    var acc = 0;
    for (var j = 0; j < 8; j++) {
      var v = a[base + j];
      if (v > 2147483648) acc += v;
    }
    s += acc;
  }
  return [s, i, base, acc, j, v].join(":");
}
function varTwice(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    var acc = 0;
    var at = i;
    for (var j = 0; j < 4; j++) acc += a[at + j];
    s += acc;
    var acc = 9007199254740000;
    var at = i + 1;
    for (var k = 0; k < 4; k++) acc += a[at + k];
    s += acc;
  }
  return [s, acc, at, j, k].join(":");
}
function varOuter(a: Uint32Array): any {
  let s = 0;
  for (var i = 0; i < 5; i++) for (var i = 0; i < 4; i++) s += a[i];
  return s + ":" + i;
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
for (const f of [varNest, varShared, varTwoBounds, varThree, varNever, varBefore, varRow, varCaptured, varFilter, varTwice])
  console.log(f.name, f(col, 3), f(col, 0), f(col, 8), f(col, 70), f(col.subarray(3, 30), 3));
for (const from of [0, -0, 1, 2.5, -1, 63, 64, "2", null, undefined, NaN, true])
  console.log("from", show(from), varFrom(col, from, 3), varFrom(col, from, 1), varFrom(col, from, 65), varDown(col, from, 0), varDown(col, from, -1));
console.log("varOuter", varOuter(col));
for (var ti = 0; ti < 3; ti++) for (var tj = 0; tj < 8; tj++) var tv = col[ti * 8 + tj];
console.log("top level", ti, tj, tv);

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
