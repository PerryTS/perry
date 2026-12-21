// R-TA-VIEW: subarray under a changed species. (a) the receiver's own
// `constructor` names a constructor whose @@species makes a Uint16Array;
// (b) `Uint8Array[Symbol.species]` redefined. The site that reads the result
// must not be lowered as a Uint8Array view.
function sum_a(v: any): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function sum_b(v: any): number {
  let s = 0;
  for (let i = 0; i < v.length; i++) s = (s * 31 + v[i]) >>> 0;
  return s;
}
function wide(): Uint16Array {
  const r = new Uint16Array(4);
  r[0] = 1000;
  r[1] = 60000;
  return r;
}
const oa = new Uint8Array(32);
for (let i = 0; i < oa.length; i++) oa[i] = i + 1;
console.log("a default", sum_a(oa.subarray(2, 10)));
(oa as any).constructor = { [Symbol.species]: function (_b: any, _o: any, _l: any) { return wide(); } };
const va = oa.subarray(2, 10);
console.log("a species", va.constructor.name, va.length, sum_a(va));

const ob = new Uint8Array(32);
for (let i = 0; i < ob.length; i++) ob[i] = 2 * i + 1;
console.log("b default", sum_b(ob.subarray(4, 12)));
Object.defineProperty(Uint8Array, Symbol.species, { configurable: true, get() { return function (_b: any, _o: any, _l: any) { return wide(); }; } });
const vb = ob.subarray(4, 12);
console.log("b species", vb.constructor.name, vb.length, sum_b(vb));
