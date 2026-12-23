// R-DIFF-CLIP + R-GUARD-BIND: the guard `n - pos < 4` (named and direct)
// with every kind of `pos`. Printed values must match Node.
const buf = new ArrayBuffer(64);
const view = new DataView(buf);
for (let i = 0; i < 64; i++) view.setUint8(i, (i * 37 + 11) & 255);
let side = 0;

function fm(n: number, pos: number): number {
  const r = n - pos;
  if (r < 4) return 0;
  return view.getUint32(pos) + pos;
}
function fd(n: number, pos: number): number {
  if (n - pos < 4) return 0;
  return view.getUint32(pos) + pos;
}
// The same two with integer callers only: `pos` has an interval here.
function im(n: number, pos: number): number {
  const r = n - pos;
  if (r < 4) return -1;
  let s = 0;
  for (let k = 0; k < 3; k++) s += view.getUint8(pos + k) + pos;
  return s + pos * 2;
}
function id(n: number, pos: number): number {
  if (n - pos < 4) return -1;
  let s = 0;
  for (let k = 0; k < 3; k++) s += view.getUint8(pos + k) + pos;
  return s + pos * 2;
}
// The guard the other way round and with `<=`, `>`, `>=`.
function ig(n: number, pos: number): string {
  if (4 > n - pos) return "a";
  if (n - pos <= 10) return "b:" + pos;
  if (!(n - pos > 20)) return "c:" + (pos + 1);
  if (30 >= n - pos) return "d:" + (pos | 0);
  return "e:" + (pos >>> 0) + ":" + (pos < 34) + ":" + (pos <= 33);
}
function show(f: () => unknown): string {
  try {
    const v = f();
    return typeof v + ":" + String(v);
  } catch (e) {
    return "throws " + (e as Error).name;
  }
}
const obj = {
  valueOf() {
    side += 7;
    return 8;
  },
};
const anys: unknown[] = [
  0, 60, 61, 4294967296, 9007199254740991, 9007199254740992, 9007199254740994, 1e300, -1, 3.5,
  NaN, Infinity, -Infinity, undefined, "7", obj, null, -0, true,
];
for (const p of anys) {
  console.log("fm", String(p), show(() => fm(64, p as any)), side);
  console.log("fd", String(p), show(() => fd(64, p as any)), side);
  console.log("fm n", String(p), show(() => fm(p as any, 8)), side);
}
const ints = [0, 1, 59, 60, 61, 64, 4294967296, 9007199254740991, 9007199254740992, 9007199254740994];
for (let j = 0; j < ints.length; j++) {
  const p = ints[j];
  console.log("im", p, show(() => im(64, p)), show(() => id(64, p)), ig(64, p), ig(40, p));
}
for (let p = 0; p < 70; p += 3) console.log("loop", p, im(64, p), id(64, p), ig(64, p));
console.log(show(() => im(64, -1)), show(() => id(64, -1)), ig(64, -1), ig(64, -9007199254740992));
