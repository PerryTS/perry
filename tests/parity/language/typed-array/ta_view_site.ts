// R-TA-VIEW: element reads and stores through `subarray` views of
// `new Uint8Array(n)` owners take the proven path while no view of the
// owner exposes its buffer; views whose buffer may be observed, detached,
// aliased or resized keep the checked path.
function sumA(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i];
  return s;
}
const a = new Uint8Array(64);
for (let i = 0; i < a.length; i++) a[i] = (i * 5) & 0xff;
const va = a.subarray(8, 24);
const vva = va.subarray(2, 10);
console.log("view", sumA(a), sumA(va), sumA(vva), va.length, vva.length);

// an out-of-line owner
function sumB(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i] * (i + 1);
  return s;
}
const big = new Uint8Array(100000);
for (let i = 0; i < big.length; i++) big[i] = i & 0xff;
console.log("big", sumB(big.subarray(99990)), sumB(big.subarray(1000, 1010)), sumB(big.subarray(5).subarray(7, 12)));

// a store through a view reaches the owner; out-of-range keys go nowhere
function fillC(d: Uint8Array): void {
  for (let i = 0; i < d.length; i++) d[i] = i + 100;
  d[d.length] = 1;
  d[-1] = 1;
}
const c = new Uint8Array(16);
fillC(c.subarray(4, 8));
fillC(c);
console.log("store", Array.from(c).join(","));

// a view with own properties (its bag holds the owner)
function sumE(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i];
  return s + (d[d.length + 3] ?? 1000);
}
const e = new Uint8Array(10);
for (let i = 0; i < e.length; i++) e[i] = i * 3;
const ve: any = e.subarray(3);
ve.tag = "x";
console.log("bag", sumE(ve), ve.tag, sumE(e));

// a sibling view's buffer read, then a DataView write
function sumF(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i];
  return s;
}
const f = new Uint8Array(12);
const vf = f.subarray(2, 6);
const dv = new DataView(f.subarray(0, 1).buffer);
dv.setUint8(3, 77);
console.log("dataview", sumF(vf));

// byteOffset aliasing
function sumG(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i];
  return s;
}
const g = new Uint8Array(12);
const vg = g.subarray(4);
const alias = new Uint8Array(vg.buffer, vg.byteOffset, vg.byteLength);
alias[0] = 99;
console.log("alias", sumG(vg), g[4]);

// the owner's buffer is transferred: every view is detached
function sumH(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < 4; i++) s += d[i] ?? -1;
  return s;
}
const h = new Uint8Array(8);
for (let i = 0; i < h.length; i++) h[i] = i + 1;
const vh = h.subarray(2, 6);
console.log("before", sumH(vh));
const moved = (h.buffer as any).transfer();
console.log("detached", sumH(vh), vh.length, h.length, new Uint8Array(moved)[3]);

// a resizable buffer's views
function sumR(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s += d[i] + 1;
  return s;
}
const rab = new ArrayBuffer(8, { maxByteLength: 16 } as any);
const r = new Uint8Array(rab);
const vr = r.subarray(2);
(rab as any).resize(16);
console.log("rab", sumR(vr), vr.length, sumR(r));
