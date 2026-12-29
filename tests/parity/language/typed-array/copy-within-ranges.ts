// `copyWithin` on every element size: every range of a short array, over
// itself in both directions, through the method and through a key only known
// at run time.
const kinds = [
  () => new Int8Array(7), () => new Uint8Array(7), () => new Uint8ClampedArray(7), () => new Int16Array(7),
  () => new Uint16Array(7), () => new Int32Array(7), () => new Uint32Array(7), () => new Float32Array(7),
  () => new Float64Array(7), () => new BigInt64Array(7), () => new BigUint64Array(7),
];
const bytes = (a: any) => new Uint8Array(a.buffer, a.byteOffset, a.byteLength);
function start(a: any): any {
  const b = bytes(a);
  for (let i = 0; i < b.length; i++) b[i] = i * 37 + 11;
  return a;
}
function sum(h: number, a: any): number {
  const b = bytes(a);
  for (let i = 0; i < b.length; i++) h = (Math.imul(h, 31) + b[i]) | 0;
  return h;
}
const key = process.argv.length > 100 ? "fill" : ["copy", "Within"].join("");
for (const make of kinds) {
  let direct = 7, named = 7, same = true;
  for (let t = -8; t <= 8; t++) for (let s = -8; s <= 8; s++) for (let e = -8; e <= 9; e++) {
    const a = start(make()), b = start(make());
    const end = e === 9 ? undefined : e;
    if (a.copyWithin(t, s, end) !== a || b[key](t, s, end) !== b) same = false;
    direct = sum(direct, a);
    named = sum(named, b);
  }
  console.log(make().constructor.name, direct, named, same);
}
// The same on receivers whose kind the program shows.
function u8(h: number) { for (let t = 0; t < 40; t += 3) for (let s = 0; s < 40; s += 7) { const a = new Uint8Array(40); for (let i = 0; i < 40; i++) a[i] = i * 5; a.copyWithin(t, s, 33); h = sum(h, a); } return h; }
function i16(h: number) { for (let t = 0; t < 40; t += 3) for (let s = 0; s < 40; s += 7) { const a = new Int16Array(40); for (let i = 0; i < 40; i++) a[i] = i * 805; a.copyWithin(t, s, 33); h = sum(h, a); } return h; }
function f32(h: number) { for (let t = 0; t < 40; t += 3) for (let s = 0; s < 40; s += 7) { const a = new Float32Array(40); for (let i = 0; i < 40; i++) a[i] = i * 1.5; a.copyWithin(t, s, 33); h = sum(h, a); } return h; }
function f64(h: number) { for (let t = 0; t < 40; t += 3) for (let s = 0; s < 40; s += 7) { const a = new Float64Array(40); for (let i = 0; i < 40; i++) a[i] = i * 1.5; a.copyWithin(t, s, 33); h = sum(h, a); } return h; }
function b64(h: number) { for (let t = 0; t < 40; t += 3) for (let s = 0; s < 40; s += 7) { const a = new BigInt64Array(40); for (let i = 0; i < 40; i++) a[i] = BigInt(i) * 12345678901n; a.copyWithin(t, s, 33); h = sum(h, a); } return h; }
console.log(u8(1), i16(1), f32(1), f64(1), b64(1));
// The bits of a NaN are copied as they are.
{
  const n = new Float32Array(3), w = new Uint32Array(n.buffer);
  w[0] = 0x7fa00001; w[1] = 0xffc12345;
  n.copyWithin(1, 0);
  console.log(w[1].toString(16), w[2].toString(16));
}
