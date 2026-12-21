// R-TA-OWNER-COPY: new K(typedArrayOrArray) allocates its own buffer; new K(arrayBuffer) is a view.
const src = new Uint8Array(32);
for (let i = 0; i < 32; i++) src[i] = i * 3;
const list: number[] = [];
for (let i = 0; i < 32; i++) list.push(i * 5 + 1);
function sum(a: Uint8Array) {
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i];
  return s;
}
const a = new Uint8Array(src);
a[0] = 200;
let t = 0;
for (let i = 0; i < a.length; i++) t += a[i];
console.log(sum(a), t, src[0], a.length);
const b = new Uint8Array(list);
let u = 0;
for (let i = 0; i < b.length; i++) u += b[i];
console.log(u, b[31], b[40]);
const f = new Int32Array(new Float64Array([1.5, -2.5, 3e9]));
console.log(f[0], f[1], f[2], f.length);
const g = new Uint8Array(Buffer.from("abc"));
g[0] = 65;
console.log(g[0], g[1], g[2], g.length);
const ab = new ArrayBuffer(16);
const v = new Uint8Array(ab);
v[1] = 9;
console.log(new Uint8Array(ab)[1], v.length);
function mk(x: any) {
  const r = new Uint8Array(x);
  r[1] = 7;
  return r;
}
const m1 = mk(src);
const m2 = mk(ab);
console.log(m1[1], src[1], m2[1], v[1]);
const n = new Uint16Array(new Uint8Array([1, 2, 255]));
n[0] = 70000;
console.log(n[0], n[2], n.length);
