// R-TA-SLICE-OWNER (ta_slice.rs): an own `constructor` put on the receiver
// by Object.assign or Reflect.set is refused (recv:own-constructor; CWN
// S-b). The `__proto__` store case is a runtime gap today (perry ignores
// `u.__proto__ = ...` on a typed array; pending/ta-proto-setter-gap.ts).
function sum(r: any): number {
  let s = 0;
  for (let i = 0; i < r.length; i++) s = (s * 31 + (r[i] | 0)) >>> 0;
  return s;
}
function show(label: string, r: any): void {
  console.log(label, r.BYTES_PER_ELEMENT, r.length, sum(r), r.constructor.name);
}
// Sb2: Object.assign of constructor.
{
  const u = new Uint8Array(6);
  for (let i = 0; i < u.length; i++) u[i] = 240 + i;
  Object.assign(u, { constructor: Int16Array });
  show("Sb2", u.slice());
}
// Sb3: Reflect.set of constructor.
{
  const u = new Uint8Array(6);
  for (let i = 0; i < u.length; i++) u[i] = 230 + i;
  Reflect.set(u, "constructor", Float32Array);
  show("Sb3", u.slice());
}
