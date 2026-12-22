"use strict";
// R-TA-SITE-NULLISH-VIEW after the program changes Uint8Array[Symbol.species]:
// `subarray` of a Uint8Array then makes an Int8Array view. The site keeps
// node's values (signed bytes) for the view and throws node's TypeError for
// `undefined` and `null`.
function attempt(name: string, f: () => unknown): void {
  try {
    console.log(name, f());
  } catch (e: any) {
    console.log(name, "threw", e.constructor.name);
  }
}
function sum(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += d[i];
  return s;
}
function put(d: Uint8Array, i: number, x: number): number {
  d[i] = x;
  return d[i];
}
const owner = new Uint8Array(12);
for (let i = 0; i < owner.length; i++) owner[i] = i * 23 + 100;
const before = owner.subarray(1, 9);
if (process.argv.length > 0) {
  Object.defineProperty(Uint8Array, Symbol.species, {
    get() {
      return Int8Array;
    },
    configurable: true,
  });
}
const after = owner.subarray(1, 9);
console.log(before.constructor.name, after.constructor.name);
attempt("sum before", () => sum(before, before.length));
attempt("sum after", () => sum(after, after.length));
attempt("put after", () => put(after, 2, 200));
attempt("sum undefined", () => sum(undefined as any, 1));
attempt("put null", () => put(null as any, 0, 1));
console.log(owner.join(), Array.from(after).join());
