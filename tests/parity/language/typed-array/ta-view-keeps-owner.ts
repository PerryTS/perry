// Views that transfer nothing leave their typed array as it is: `subarray`
// (also of a view, also in a loop), a `buffer` that is only measured, a
// read-only DataView. Controls: a view over a resizable ArrayBuffer follows
// its `resize`, a view over a WebAssembly memory is emptied by `grow`.
function sum(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function fill(a: Uint32Array, n: number, x: number): void { for (let i = 0; i < n; i++) a[i] = x; }
function sumB(a: Buffer, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function scale(v: Uint32Array, k: number): void { for (let i = 0; i < v.length; i++) v[i] = v[i] * k; }
const a = new Uint32Array(1500);
for (let i = 0; i < 1500; i++) a[i] = i + 1;
const v = a.subarray(1, 3);
v[0] = 50;
const w = a.subarray(10, 20).subarray(2, 4);
w[1] = 60;
let t = 0;
for (let i = 0; i < 100; i++) { const s = a.subarray(i, i + 4); scale(s, 2); t += s[0] + s[3]; }
console.log(a.subarray(4, 9).buffer.byteLength, new DataView(a.subarray(2, 4).buffer).getUint32(4, true));
a[4] = 7;
fill(a, 3, 9);
console.log(a.length, a[1], a[13], a[4], t, sum(a, 1500), v.length, w.length);
const b = Buffer.alloc(1500, 2);
const bv = b.subarray(1, 3);
bv[0] = 9;
b.slice(5, 7)[1] = 4;
console.log(b.length, b[1], b[6], sumB(b, 1500));
const rab = new (ArrayBuffer as any)(8, { maxByteLength: 16 });
const r = new Uint8Array(rab);
const rf = new Uint8Array(rab, 0, 6);
r[5] = 3;
rab.resize(4);
console.log(r.length, r[5], rf.length, rf[1]);
rab.resize(12);
console.log(r.length, r[5], rf.length, rf[5]);
const m = new WebAssembly.Memory({ initial: 1 });
const mv = new Uint8Array(m.buffer);
mv[3] = 5;
m.grow(1);
console.log(mv.length, mv[3], new Uint8Array(m.buffer)[3], new Uint8Array(m.buffer).length);
export {};
