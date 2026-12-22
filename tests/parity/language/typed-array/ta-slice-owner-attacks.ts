// R-TA-SLICE-OWNER attacks on single receivers (perry-wpfacts ta_slice.rs):
// a `slice` / `with` result is an owner of its receiver's kind only when the
// species is the intrinsic one for every receiver. Each case reads its
// result in a loop and prints BYTES_PER_ELEMENT, the length and a checksum;
// compared with node, plain and PERRY_VERIFY_FACTS=1. Proven: C1, C2, C10
// (and C18 in ta-slice-owner-class.ts). Program-wide species writes are in
// ta-slice-owner-species.ts. (A `__proto__` store on a typed array is not
// here: perry's runtime ignores it today, a separate gap.)
function sum(r: any): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + (r[i] | 0)) >>> 0;
  return s;
}
function show(label: string, r: any): void {
  console.log(label, r.BYTES_PER_ELEMENT, r.length, sum(r), r.constructor.name);
}
function c1(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) {
    r[i] = (r[i] * 3 + i) & 255;
    s = (s * 31 + r[i]) >>> 0;
  }
  return s;
}

// C1: slice of a view (owner kind 1, proven).
{
  const u = new Uint8Array(64);
  for (let i = 0; i < u.length; i++) u[i] = i * 5;
  const v = u.subarray(8, 40);
  const r = v.slice();
  console.log("C1", c1(r), r.length, u[8], v[0]);
}
// C2: with (TypedArrayCreateSameType, proven).
function c2(r: Int16Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + r[i]) >>> 0;
  return s;
}
{
  const u = new Int16Array(16);
  for (let i = 0; i < u.length; i++) u[i] = i * -7;
  const r = u.with(0, 5);
  console.log("C2", c2(r), r.length, u[0]);
}
// C3: own constructor on the receiver.
{
  const u = new Uint8Array(8);
  for (let i = 0; i < u.length; i++) u[i] = 200 + i;
  (u as any).constructor = Float64Array;
  show("C3", u.slice());
}
// C5: a subclass with a species getter.
{
  class Sub extends Uint8Array {
    static get [Symbol.species]() {
      return Uint16Array;
    }
  }
  const s = new Sub(6);
  for (let i = 0; i < s.length; i++) s[i] = 250 + i;
  show("C5", s.slice(1));
}
// C8: setPrototypeOf on the receiver.
{
  const u = new Uint8Array(6);
  for (let i = 0; i < u.length; i++) u[i] = i + 1;
  const P = Object.create(Uint8Array.prototype);
  Object.defineProperty(P, "constructor", { value: Float32Array });
  Object.setPrototypeOf(u, P);
  show("C8", u.slice());
}
// C9: receivers of mixed kinds at one site.
function c9(x: any): any {
  return x.slice(1);
}
{
  const a = new Uint8Array([1, 2, 3, 255]);
  const b = new Float64Array([1.5, -2.5, 3.25]);
  show("C9a", c9(a));
  show("C9b", c9(b));
}
// C10: slice of a length-tracking view of a resizable buffer, then resize.
function c10(r: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + r[i]) >>> 0;
  return s;
}
{
  const ab = new (ArrayBuffer as any)(16, { maxByteLength: 64 }) as ArrayBuffer;
  const t = new Uint8Array(ab);
  for (let i = 0; i < t.length; i++) t[i] = i * 9;
  const r = t.slice(2);
  (ab as any).resize(4);
  console.log("C10", c10(r), r.length, t.length);
}
// C11: subarray aliasing stays visible (no owner).
{
  const u = new Uint8Array(16);
  const v = u.subarray(4, 12);
  v[0] = 77;
  const r = u.slice(4, 12);
  u[4] = 88;
  console.log("C11", v[0], r[0], u[4]);
}
// C12: a computed key that may name `constructor` stored on the receiver.
function key(i: number): string {
  return i > 2 ? "constructor" : "x" + i;
}
{
  const u = new Uint8Array(5);
  for (let i = 0; i < u.length; i++) u[i] = i * 50;
  for (let i = 0; i < 4; i++) (u as any)[key(i)] = Int32Array;
  show("C12", u.slice());
}
// C17: a store onto a subclass instance.
{
  class X extends Uint8Array {}
  const x = new X(5);
  for (let i = 0; i < x.length; i++) x[i] = i * 3;
  (x as any).constructor = Int16Array;
  show("C17", x.slice());
}
// C19: defineProperty on a receiver.
{
  const u = new Uint8Array(5);
  for (let i = 0; i < u.length; i++) u[i] = i * 7;
  Object.defineProperty(u, "constructor", { value: Uint32Array });
  show("C19", u.slice());
}
