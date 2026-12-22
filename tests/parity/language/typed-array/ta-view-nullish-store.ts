"use strict";
// R-TA-SITE-NULLISH-VIEW (F6): stores through a view, `undefined` or `null` receiver
// in strict code. A Number is stored inline (every kind's conversion); a
// String or an object goes through ToNumber in the runtime exit; a nullish
// receiver throws before the value is converted.
function mk(n: number): [Uint8Array, Int16Array, Float64Array, Uint8ClampedArray] {
  return [
    new Uint8Array(n + 2).subarray(1),
    new Int16Array(n + 2).subarray(1),
    new Float64Array(n + 2).subarray(1),
    new Uint8ClampedArray(n + 2).subarray(1),
  ];
}
const log: string[] = [];
function stU8(d: Uint8Array, i: number, x: number): void { d[i] = x; }
function stI16(d: Int16Array, i: number, x: number): void { d[i] = x; }
function stF64(d: Float64Array, i: number, x: number): void { d[i] = x; }
function stC8(d: Uint8ClampedArray, i: number, x: number): void { d[i] = x; }
function stAny(d: Uint8Array, i: number, x: any): void { d[i] = x; }
function stVal(d: Uint8Array, i: number, x: any): number { return (d[i] = x); }
function stUnion(d: Uint8Array | undefined, i: number, x: number): number | undefined {
  d![i] = x;
  return d![i];
}
function stLoop(d: Uint8Array, n: number, x: number): void {
  for (let i = 0; i < n; i++) d[i] = x + i;
}
function stLane(d: Uint8Array, n: number): void {
  for (let i = 0; i < n; i++) d[i] = (i * 37) >> 1;
}
const obj = { valueOf() { log.push("valueOf"); return 258; } };

const [a, b, c, e] = mk(6);
const show = (t: any) => Array.from(t).join(",");
function attempt(name: string, f: () => unknown): void {
  log.length = 0;
  try {
    console.log(name, "ok", String(f()), log.join(""));
  } catch (err: any) {
    console.log(name, err instanceof TypeError, err.constructor.name, err.message, log.join(""));
  }
}
const u8s: (Uint8Array | undefined | null)[] = [a, undefined, null];
const i16s: (Int16Array | undefined | null)[] = [b, undefined, null];
const f64s: (Float64Array | undefined | null)[] = [c, undefined, null];
const c8s: (Uint8ClampedArray | undefined | null)[] = [e, undefined, null];
for (let r = 0; r < 3; r++) {
  attempt("stU8." + r, () => { stU8(u8s[r]!, 0, 300); stU8(u8s[r]!, 1, -1.5); stU8(u8s[r]!, 2, NaN); stU8(u8s[r]!, 9, 4); });
  attempt("stI16." + r, () => { stI16(i16s[r]!, 0, 70000); stI16(i16s[r]!, 1, -1.5); stI16(i16s[r]!, -1, 4); });
  attempt("stF64." + r, () => { stF64(f64s[r]!, 0, 0.1); stF64(f64s[r]!, 1, -0); stF64(f64s[r]!, 2, Infinity); });
  attempt("stC8." + r, () => { stC8(c8s[r]!, 0, 300); stC8(c8s[r]!, 1, -5); stC8(c8s[r]!, 2, 1.5); stC8(c8s[r]!, 3, 2.5); });
  attempt("stAny.str." + r, () => stAny(u8s[r]!, 3, "12"));
  attempt("stAny.obj." + r, () => stAny(u8s[r]!, 4, obj));
  attempt("stAny.undef." + r, () => stAny(u8s[r]!, 5, undefined));
  attempt("stVal." + r, () => stVal(u8s[r]!, 5, 513) + "/" + stVal(u8s[r]!, 5, "7"));
  attempt("stUnion." + r, () => stUnion(u8s[r] as any, 2, 259) + "/" + stUnion(u8s[r] as any, 77, 1));
  attempt("stLoop." + r, () => stLoop(u8s[r]!, 8, 250));
  attempt("stLane." + r, () => stLane(u8s[r]!, 5));
}
console.log(show(a), show(b), show(c), show(e), Object.is(c[1], -0));
