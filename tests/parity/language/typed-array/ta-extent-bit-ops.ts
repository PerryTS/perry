// An allocation extent built from the int32 operators over constants:
// the shift count is taken modulo 32, `>>>` gives a uint32, and a negative
// left operand keeps its sign under `>>`, `&`, `|` and `^` (ECMA-262 13.9,
// 13.12). A read below the length is an element; at the length, undefined.
const BITS = 3;
const NEG = -64;
const L1 = 1 << 35; // count 35 is 3: 8
const L2 = 256 >> 37; // count 37 is 5: 8
const L3 = -16 >>> 28; // uint32 4294967280 >>> 28: 15
const L4 = (-1 >>> 0) - 4294967287; // 4294967295 - 4294967287: 8
const L5 = (NEG >> 35) * -1; // -64 >> 3 is -8: 8
const L6 = -7 & 12; // 8
const L7 = -9 ^ -1; // 8
const L8 = (-8 | 3) + 13; // -5 + 13: 8
const L9 = 1 << (BITS + 64); // count 67 is 3: 8
const L10 = -2147483648 >>> 27; // 16
const lens = [L1, L2, L3, L4, L5, L6, L7, L8, L9, L10];
const a1 = new Int32Array(L1);
const a2 = new Int16Array(L2);
const a3 = new Uint16Array(L3);
const a4 = new Int8Array(L4);
const a5 = new Int32Array(L5);
const a6 = new Uint8Array(L6);
const a7 = new Int32Array(L7);
const a8 = new Int16Array(L8);
const a9 = new Int32Array(L9);
const a10 = new Uint32Array(L10);
function fill(a: { [i: number]: number; length: number }): void {
  for (let i = 0; i < a.length; i++) a[i] = i * 3 + 1;
}
fill(a1); fill(a2); fill(a3); fill(a4); fill(a5); fill(a6); fill(a7); fill(a8); fill(a9); fill(a10);
function sums(): number[] {
  let s1 = 0, s2 = 0, s3 = 0, s4 = 0, s5 = 0, s6 = 0, s7 = 0, s8 = 0, s9 = 0, s10 = 0;
  for (let i = 0; i < 8; i++) {
    s1 = (s1 + a1[i] * 2) | 0;
    s2 = (s2 + a2[i] * 2) | 0;
    s4 = (s4 + a4[i] * 2) | 0;
    s5 = (s5 + a5[i] * 2) | 0;
    s6 = (s6 + a6[i] * 2) | 0;
    s7 = (s7 + a7[i] * 2) | 0;
    s8 = (s8 + a8[i] * 2) | 0;
    s9 = (s9 + a9[i] * 2) | 0;
  }
  for (let i = 0; i < 15; i++) s3 = (s3 + a3[i] * 2) | 0;
  for (let i = 0; i < 16; i++) s10 = (s10 + a10[i] * 2) | 0;
  return [s1, s2, s3, s4, s5, s6, s7, s8, s9, s10];
}
console.log(lens.join(","));
console.log(sums().join(","));
// One past each length: undefined, so the sum is NaN.
function past(): string {
  let t = "";
  for (let i = 8; i < 9; i++) t += [a1[i] - 1, a2[i] - 1, a4[i] - 1, a5[i] - 1, a6[i] - 1, a7[i] - 1, a8[i] - 1, a9[i] - 1].join(",");
  for (let i = 15; i < 16; i++) t += "," + (a3[i] - 1);
  for (let i = 16; i < 17; i++) t += "," + (a10[i] - 1);
  return t;
}
console.log(past());
// A negative or too large extent is no length.
const BAD1 = NEG >> 3; // -8
const BAD2 = 1 << 31; // -2147483648
function tryAlloc(n: number): string {
  try {
    return String(new Int8Array(n).length);
  } catch (e) {
    return (e as Error).constructor.name;
  }
}
console.log(BAD1, BAD2, -1 >>> 0, 1 >>> 32, 5 << 32, tryAlloc(BAD1), tryAlloc(BAD2));
