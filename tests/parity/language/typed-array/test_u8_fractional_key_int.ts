// A Uint8Array read under an int32 operator (`| 0`, `>>> 0`, `&`, `^`, `<<`)
// with a key that is a Number but not an integer index (fractional,
// negative, NaN, -0, a `number` parameter): the read is the element read,
// `undefined` for a non-index key, never byte `trunc(key)`.
function lit(): string {
  const a = new Uint8Array(8);
  for (let i = 0; i < 8; i++) a[i] = i + 10;
  return [a[1.5] | 0, a[2.5] >>> 0, a[0.5] & 255, a[3.25] ^ 0, a[1.5] << 1, a[-1] | 0,
    a[-0] | 0, a[NaN as any] | 0, a[7] | 0, a[8] | 0].join(",");
}
console.log("literal", lit());

function viaParam(a: Uint8Array, k: number): number {
  return a[k] | 0;
}
const P = new Uint8Array([5, 6, 7, 8]);
console.log("param", [0, 1, 1.5, 2.999, -1, -0.5, 3, 4, NaN, Infinity].map((k) => viaParam(P, k)).join(","));

function sum(a: Uint8Array, step: number): number {
  let s = 0;
  for (let k = 0; k < a.length; k += step) s = (s + (a[k] | 0)) | 0;
  return s;
}
const Q = new Uint8Array([1, 2, 4, 8, 16, 32, 64, 128]);
console.log("step", sum(Q, 1), sum(Q, 0.5), sum(Q, 1.5), sum(Q, 2));

function plainAndInt(a: Uint8Array, k: number): string {
  return String(a[k]) + "/" + String(a[k] | 0);
}
console.log("agree", plainAndInt(Q, 1), plainAndInt(Q, 1.5), plainAndInt(Q, -2), plainAndInt(Q, 9));
