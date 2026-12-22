// R-TA-VIEW attacks: writes through the owner seen by a view in the same
// loop, overlapping sibling views, a DataView over the view's buffer, a
// `.buffer` read feeding a second Uint8Array, views of views, odd offsets.
function readView(v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}

// A: the owner is written inside the loop that reads the view
function ownerWrites(o: Uint8Array, v: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) {
    o[i + 4] = (i * 7) & 255;
    s = (s * 31 + v[i]) >>> 0;
  }
  return s;
}
const a = new Uint8Array(64);
console.log("A", ownerWrites(a, a.subarray(4, 36)), a[4], a[35], readView(a.subarray(4, 36)));

// B: overlapping sibling views, store through one, read through the other
function siblings(p: Uint8Array, q: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < p.length; i++) {
    p[i] = (p[i] + 3) & 255;
    s += q[i];
  }
  return s;
}
const b = new Uint8Array(40);
for (let i = 0; i < b.length; i++) b[i] = i;
console.log("B", siblings(b.subarray(0, 20), b.subarray(2, 22)), readView(b));

// C: a view's .buffer feeds a second Uint8Array that writes the same bytes
function viaBuffer(v: Uint8Array): number {
  const alias = new Uint8Array(v.buffer, v.byteOffset, v.length);
  let s = 0;
  for (let i = 0; i < v.length; i++) {
    alias[i] = 200 - i;
    s += v[i];
  }
  return s;
}
const c = new Uint8Array(32);
console.log("C", viaBuffer(c.subarray(8, 24)), c[8], c[23]);

// D: a DataView over the view's buffer writes while the view is read
function viaDataView(v: Uint8Array): number {
  const dv = new DataView(v.buffer, v.byteOffset, v.byteLength);
  let s = 0;
  for (let i = 0; i < v.length; i++) {
    dv.setUint8(i, (i * 5) & 255);
    s += v[i];
  }
  return s;
}
const d = new Uint8Array(48);
console.log("D", viaDataView(d.subarray(16, 40)), d[16], d[39]);

// E: a view of a view, written through the inner, read through the outer
function nested(outer: Uint8Array, inner: Uint8Array): number {
  for (let i = 0; i < inner.length; i++) inner[i] = 90 + i;
  return readView(outer);
}
const e = new Uint8Array(30);
const eo = e.subarray(5, 25);
console.log("E", nested(eo, eo.subarray(3, 9)), e[8], e[13]);

// F: clamped / empty / negative subarray arguments
const f = new Uint8Array(16);
for (let i = 0; i < 16; i++) f[i] = i * 3;
console.log("F", readView(f.subarray(-4)), readView(f.subarray(10, 4)), readView(f.subarray(2, 100)), f.subarray(20).length);

// G: Uint16 views at even byte offsets, stores through owner and view
function u16(o: Uint16Array, v: Uint16Array): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) {
    v[i] = i * 1000 + 7;
    s += o[i + 3];
  }
  return s;
}
const g = new Uint16Array(24);
console.log("G", u16(g, g.subarray(3, 15)), g[3], g[14]);

// H: out-of-range reads and stores through a view never reach the owner
function edges(v: Uint8Array): string {
  v[v.length] = 77;
  v[-1] = 77;
  return [v[v.length], v[-1], v[0]].join(",");
}
const h = new Uint8Array(12);
console.log("H", edges(h.subarray(4, 8)), h[3], h[8]);

// I: views made in a loop over one owner while the owner is rewritten
const rows = new Uint8Array(4 * 6);
for (let i = 0; i < rows.length; i++) rows[i] = i;
let prev = rows.subarray(0, 6);
let acc = 0;
for (let r = 1; r < 4; r++) {
  const cur = rows.subarray(r * 6, r * 6 + 6);
  for (let i = 0; i < 6; i++) {
    cur[i] = (cur[i] - prev[i]) & 255;
    acc = (acc * 33 + cur[i]) >>> 0;
  }
  prev = cur;
}
console.log("I", acc, readView(rows));
