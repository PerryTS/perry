// Integer subtraction reductions. LLVM 22's runtime unroller split a loop
// like `s = (s - a[i & 63]) | 0` into parallel accumulators and joined them
// with alternating signs, so the result skipped every other element's sign
// (`-32` for `1..64` instead of `-2080`). The closures at the bottom keep
// the module shape of the first report.

const i8 = new Int8Array(64);
const u8 = new Uint8Array(64);
const i16 = new Int16Array(64);
const i32 = new Int32Array(64);
const u32 = new Uint32Array(64);
const plain: number[] = [];
for (let i = 0; i < 64; i++) {
  i8[i] = (i * 37) - 100;
  u8[i] = i * 3 + 1;
  i16[i] = i * 1031 - 30000;
  i32[i] = i % 7 === 0 ? -2147483648 + i : i * 0x01234567;
  u32[i] = 0xffffffff - i * 0x01234567;
  plain.push(i + 1);
}

function subI8(a: Int8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) | 0;
  return s;
}
function subU8(a: Uint8Array, n: number): number {
  let s = -1;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) | 0;
  return s;
}
function subI16(a: Int16Array, n: number): number {
  let s = 7;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) | 0;
  return s;
}
function subI32(a: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) | 0;
  return s;
}
function subU32(a: Uint32Array, n: number): number {
  let s = -1;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) | 0;
  return s;
}
function subU32Unsigned(a: Uint32Array, n: number): number {
  let s = 4294967295;
  for (let i = 0; i < n; i++) s = (s - a[i & 63]) >>> 0;
  return s;
}
function minusEquals(a: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    s -= a[i & 63];
    s |= 0;
  }
  return s;
}
function plusNegated(a: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + -a[i & 63]) | 0;
  return s;
}
function unmasked(a: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n && i < 64; i++) s = (s - a[i]) | 0;
  return s;
}
function doubles(a: number[], n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s - a[i & 63];
  return s;
}
// Controls the unroller always joined correctly.
function addU32(a: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (s + a[i & 63]) | 0;
  return s;
}
function xorI32(a: Int32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = s ^ a[i & 63];
  return s;
}

const counts = [0, 1, 2, 3, 4, 5, 63, 64, 65, 100, 1000, 4099];
for (const n of counts) {
  console.log(
    n,
    subI8(i8, n),
    subU8(u8, n),
    subI16(i16, n),
    subI32(i32, n),
    subU32(u32, n),
    subU32Unsigned(u32, n),
    minusEquals(i32, n),
    plusNegated(u8, n),
    unmasked(u8, n),
    doubles(plain, n),
    addU32(u32, n),
    xorI32(i32, n),
  );
}
console.log(subU32(u32, 100), subU8(u8, 64), subU32Unsigned(u32, 1000));

const observe = (x: number): number => x + 1;
console.log(observe(1), [7, 9].map((v) => subU8(u8, v)).join(","));
