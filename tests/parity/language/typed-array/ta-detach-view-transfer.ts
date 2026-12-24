// A typed array whose buffer is transferred through a VIEW of it is detached
// like one whose own `buffer` was transferred (ECMA-262 25.1.3.5
// DetachArrayBuffer empties the one data block; 10.4.5.x: every typed array
// over it is out of bounds): length 0, every read `undefined`, every store
// dropped. Each form runs for an array whose elements live inline (8) and one
// past 4096 bytes (1500), before a loop in a callee, and from inside the loop.
function sum(a: Uint32Array, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function fill(a: Uint32Array, n: number, x: number): void { for (let i = 0; i < n; i++) a[i] = x; }
function sumB(a: Buffer, n: number): number { let s = 0; for (let i = 0; i < n; i++) s += a[i]; return s; }
function make(n: number): Uint32Array { const a = new Uint32Array(n); for (let i = 0; i < n; i++) a[i] = i + 1; return a; }
function report(tag: string, a: Uint32Array): void {
  a[4] = 7;
  fill(a, 6, 3);
  console.log(tag, a.length, a.byteLength, a[3], a[4], sum(a, 8), 3 in a);
}
function direct(n: number): void {
  const a = make(n);
  console.log("before", sum(a, 8));
  (a.subarray(1, 3).buffer as any).transfer();
  report("direct " + n, a);
}
function named(n: number): void {
  const a = make(n);
  const v = a.subarray(1, 3);
  const b: any = v.buffer;
  const nb = b.transfer();
  report("named " + n, a);
  console.log(v.length, b.byteLength, b.detached, nb.byteLength, new Uint32Array(nb)[2]);
}
function fixedLength(n: number): void {
  const a = make(n);
  const nb = (a.subarray(1, 3).buffer as any).transferToFixedLength(8);
  report("fixed " + n, a);
  console.log(nb.byteLength, new Uint32Array(nb)[1]);
}
function cloneList(n: number): void {
  const a = make(n);
  structuredClone(1, { transfer: [a.subarray(1, 3).buffer] } as any);
  report("clone " + n, a);
}
function viewOfView(n: number): void {
  const a = make(n);
  const w = a.subarray(1, 7).subarray(1, 3);
  console.log(w[0], w.byteOffset);
  (w.buffer as any).transfer();
  report("view of view " + n, a);
  console.log(w.length, w[0]);
}
function dataView(n: number): void {
  const a = make(n);
  const dv = new DataView(a.subarray(1, 3).buffer);
  console.log(dv.getUint32(4, true));
  (dv.buffer as any).transfer();
  report("data view " + n, a);
}
function secondView(n: number): void {
  const a = make(n);
  const u = new Uint8Array(a.subarray(1, 3).buffer, 4, 8);
  console.log(u[0]);
  structuredClone(u, { transfer: [u.buffer] } as any);
  report("second view " + n, a);
  console.log(u.length);
}
function buffers(n: number): void {
  const a = Buffer.alloc(n, 2);
  const b = Buffer.alloc(n, 3);
  console.log(sumB(a, 8), sumB(b, 8));
  (a.subarray(1, 3).buffer as any).transfer();
  (b.slice(1, 3).buffer as any).transfer();
  a[4] = 7; b[4] = 7;
  console.log("buffer " + n, a.length, b.length, a[3], b[4], sumB(a, 8), sumB(b, 8));
}
// The transfer runs inside the loop: in a callee, in a valueOf, in a getter.
function detachAt(v: Uint32Array, i: number): number { if (i === 5) (v.buffer as any).transfer(); return 1; }
function inCallee(a: Uint32Array, v: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { s += a[i] + detachAt(v, i); a[i] = 3; }
  return s;
}
function inValueOf(a: Uint32Array, n: number, x: any): number {
  let s = 0;
  for (let i = 0; i < n; i++) { a[i] = x; s += a[i]; }
  return s;
}
function inGetter(a: Uint32Array, n: number, o: { n: number }): number {
  let s = 0;
  for (let i = 0; i < n; i++) { s += a[i] * o.n; a[i + 1] = 9; }
  return s;
}
function inside(n: number): void {
  const a = make(n);
  console.log("callee " + n, inCallee(a, a.subarray(1, 3), 8), a.length, a[0], a[7]);
  const b = make(n);
  const vb = b.subarray(1, 3);
  let calls = 0;
  const x = { valueOf() { if (++calls === 3) (vb.buffer as any).transfer(); return 2; } };
  console.log("valueOf " + n, inValueOf(b, 8, 5), inValueOf(b, 8, x), b.length, b[0]);
  const c = make(n);
  const vc = c.subarray(1, 3);
  let reads = 0;
  const o = { get n() { if (++reads === 4) (vc.buffer as any).transfer(); return 2; } };
  console.log("getter " + n, inGetter(c, 7, { n: 1 }), inGetter(c, 7, o), c.length, c[0]);
}
for (const n of [8, 1500]) {
  direct(n); named(n); fixedLength(n); cloneList(n); viewOfView(n); dataView(n); secondView(n); buffers(n); inside(n);
}
export {};
