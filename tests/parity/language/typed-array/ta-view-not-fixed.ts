// R-TA-VIEW / R-TA-SITE: an array over a resizable ArrayBuffer or over a
// SharedArrayBuffer is no fixed-length owner: its length follows resize, and
// a subarray view of it must not be proven as a view of a plain owner.
function sum_r(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function sum_s(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
const rab = new (ArrayBuffer as any)(8, { maxByteLength: 16 });
const r = new Uint8Array(rab);
for (let i = 0; i < r.length; i++) r[i] = i + 1;
const rv = r.subarray(2, 6);
console.log("r", r.length, sum_r(r), sum_r(rv));
rab.resize(16);
for (let i = 0; i < r.length; i++) r[i] = 3 * i + 1;
console.log("r grown", r.length, sum_r(r), sum_r(rv));
rab.resize(4);
console.log("r shrunk", r.length, sum_r(r), rv.length, sum_r(rv));

const sab = new SharedArrayBuffer(16);
const s = new Uint8Array(sab);
for (let i = 0; i < s.length; i++) s[i] = 5 * i + 2;
const alias = new Uint8Array(sab, 4, 8);
alias[0] = 250;
const sv = s.subarray(3, 11);
console.log("s", s.length, sum_s(s), sum_s(sv), sum_s(alias));
