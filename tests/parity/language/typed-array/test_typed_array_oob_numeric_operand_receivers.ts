// Out-of-bounds typed-array reads in numeric operators: ToNumber(undefined)
// is NaN, so every line prints NaN / false for the OOB operands, whatever the
// receiver spelling (parameter, module const, closure capture, field, local).

function addP(S: Int32Array, i: number): number { return 1000 + S[i]; }
function subP(S: Int32Array, i: number): number { return 1000 - S[i]; }
function mulP(S: Int32Array, i: number): number { return 2 * S[i]; }
function divP(S: Int32Array, i: number): number { return S[i] / 2; }
function modP(S: Int32Array, i: number): number { return S[i] % 3; }
function ltP(S: Int32Array, i: number): boolean { return S[i] < 5; }
function orP(S: Int32Array, i: number): number { return S[i] | 0; }
function addR(S: Int32Array, i: number): number { return S[i] + 1000; }
function addRR(S: Int32Array, i: number, j: number): number { return S[i] + S[j]; }
function negP(S: Int32Array, i: number): number { return -S[i]; }

const i32 = Int32Array.from([-5, 100000, 7, 999]);
const kinds: any[] = [
  Int8Array.from([1, 2, 3, 4]),
  Uint8Array.from([1, 2, 3, 4]),
  Uint8ClampedArray.from([1, 2, 3, 4]),
  Int16Array.from([1, 2, 3, 4]),
  Uint16Array.from([1, 2, 3, 4]),
  Int32Array.from([1, 2, 3, 4]),
  Uint32Array.from([1, 2, 3, 4]),
  Float32Array.from([1, 2, 3, 4]),
  Float64Array.from([1, 2, 3, 4]),
];

console.log("param in", addP(i32, 3), subP(i32, 3), mulP(i32, 3), divP(i32, 3), modP(i32, 3), ltP(i32, 3), orP(i32, 3));
console.log("param oob", addP(i32, 99), subP(i32, 99), mulP(i32, 99), divP(i32, 99), modP(i32, 99), ltP(i32, 99), orP(i32, 99));
console.log("param neg", addP(i32, -1), subP(i32, -1), mulP(i32, -1), divP(i32, -1), modP(i32, -1));
console.log("param more", addR(i32, 99), addRR(i32, 0, 99), addRR(i32, 0, 1), negP(i32, 99), negP(i32, 2));

console.log("const", 1000 + i32[99], 1000 - i32[99], 2 * i32[99], i32[99] / 2, i32[99] % 3, i32[99] + 1, i32[3] + 1);

function closure(): () => number[] {
  const C = Int32Array.from([10, 20]);
  return () => [1000 + C[5], 1000 - C[5], 2 * C[5], C[5] + C[0], C[1] + 1];
}
console.log("capture", closure()());

class Holder {
  S: Int32Array;
  F: Float64Array;
  constructor() {
    this.S = Int32Array.from([10, 20]);
    this.F = Float64Array.from([1.5, 2.5]);
  }
  sum(i: number): number[] {
    return [1000 + this.S[i], 1000 - this.S[i], 2 * this.S[i], this.F[i] + 1, this.F[i] * 2];
  }
}
const h = new Holder();
console.log("field in", h.sum(1));
console.log("field oob", h.sum(9));

function local(i: number): number[] {
  const L = new Float32Array(4);
  L[0] = 1.5;
  return [1000 + L[i], 1000 - L[i], 2 * L[i], L[i] / 2, L[i] + L[0]];
}
console.log("local in", local(0));
console.log("local oob", local(7));

function anyKind(S: Int16Array, i: number): number[] {
  return [S[i] + 1, 1 - S[i], S[i] * 3, S[i] / 4];
}
for (let k = 0; k < kinds.length; k++) {
  const S = kinds[k];
  console.log("kind", k, anyKind(S, 1), anyKind(S, 9), 7 + S[9], 7 * S[9], S[9] - 7);
}

function u32P(S: Uint32Array, i: number): number { return 1 + S[i]; }
function f64P(S: Float64Array, i: number): number { return 1 + S[i]; }
function u8P(S: Uint8Array, i: number): number { return 1 + S[i]; }
function f32P(S: Float32Array, i: number): number { return 1 - S[i]; }
console.log("kinds param", u32P(new Uint32Array(2), 5), f64P(new Float64Array(2), 5), u8P(new Uint8Array(2), 5), f32P(new Float32Array(2), 5));
console.log("kinds in", u32P(Uint32Array.from([7]), 0), f64P(Float64Array.from([7.5]), 0), u8P(Uint8Array.from([7]), 0), f32P(Float32Array.from([7.5]), 0));

// typeof / === must still see undefined; String keeps "undefined".
function raw(S: Int32Array, i: number): string { return typeof S[i] + " " + (S[i] === undefined) + " " + String(S[i]); }
console.log("raw", raw(i32, 99), raw(i32, 0));

// a loop sum that walks one past the end
function sumPast(S: Int32Array): number {
  let s = 0;
  for (let i = 0; i <= S.length; i++) s += S[i];
  return s;
}
function sumIn(S: Int32Array): number {
  let s = 0;
  for (let i = 0; i < S.length; i++) s += S[i];
  return s;
}
console.log("loop", sumPast(i32), sumIn(i32));

// ---- let-bound reads, compound assignment, number[] receivers ----
function viaLet(S: Int32Array, i: number): number[] {
  const n = S[i];
  let m = S[i];
  m = m * 2;
  return [n * 2, n + 1, 1 + n, n - 1, m, n / 2];
}
function feistel(S: Int32Array, x: number): number {
  let n = S[(x >>> 24) & 7];
  n += S[(x >> 16) & 7];
  n ^= S[(x >> 8) & 7];
  n += S[x & 7];
  return n | 0;
}
function accum(S: Float64Array, i: number): number {
  let s = 1;
  s += S[i];
  s -= S[i];
  s *= S[i];
  return s;
}

console.log("let in", viaLet(i32, 1));
console.log("let oob", viaLet(i32, 9));
console.log("feistel", feistel(Int32Array.from([1, 2, 3, 4, 5, 6, 7, 8]), 0x12345678), feistel(i32, 0x12345678));
console.log("accum", accum(Float64Array.from([2]), 0), accum(Float64Array.from([2]), 4));

function addA(A: number[], i: number): number { return 1000 + A[i]; }
function mulA(A: number[], i: number): number { return 2 * A[i]; }
const A3 = [1, 2, 3];
const B: number[] = [];
for (let i = 0; i < 4; i++) B.push(i * 1.5);
function loc(i: number): number[] {
  const L = [1.5, 2.5, 3.5];
  return [1000 + L[i], 1000 - L[i], 2 * L[i]];
}
console.log("arr", addA(A3, 1), addA(A3, 9), mulA(A3, 9), 1000 + A3[9], 1000 - A3[9], 1000 + B[9], 2 * B[9]);
console.log("arrloc", loc(1), loc(9));
