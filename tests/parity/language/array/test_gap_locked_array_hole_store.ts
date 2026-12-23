"use strict";
// Filling a hole adds a property: a sealed or non-extensible array refuses it.
function put(a: any[], k: number, x: any): void { a[k | 0] = x; }
for (const lock of [Object.freeze, Object.seal, Object.preventExtensions, (x: any) => x] as any[]) {
  for (const x of [50, 0.5, "s"]) {
    const a: any[] = [1, 2, , 4];
    lock(a);
    for (const k of [1, 2, 4]) {
      try { put(a, k, x); console.log("ok", k); } catch (e) { console.log((e as Error).name, k); }
    }
    console.log(a.length, 2 in a, a.join());
  }
}
