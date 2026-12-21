"use strict";
// R-TA-SITE-NULLISH-VIEW and the species of `subarray`: a subclass of
// Uint8Array (its views are the subclass), a subclass whose species is
// Uint8Array, and a subclass whose species is another kind. Each site also
// sees `undefined` and `null`; those throw node's TypeError.
function attempt(name: string, f: () => unknown): void {
  try {
    console.log(name, f());
  } catch (e: any) {
    console.log(name, "threw", e.constructor.name);
  }
}
class Bytes extends Uint8Array {
  tag(): string {
    return "Bytes";
  }
}
class Plain extends Uint8Array {
  static get [Symbol.species](): any {
    return Uint8Array;
  }
}
class Wide extends Uint8Array {
  static get [Symbol.species](): any {
    return Int16Array;
  }
}
function fill(d: Uint8Array): Uint8Array {
  for (let i = 0; i < d.length; i++) d[i] = i * 37 + 200;
  return d;
}
function sumA(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += d[i];
  return s;
}
function putA(d: Uint8Array, i: number, x: number): number {
  d[i] = x;
  return d[i];
}
function sumB(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += d[i];
  return s;
}
function putB(d: Uint8Array, i: number, x: number): number {
  d[i] = x;
  return d[i];
}
function sumC(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += d[i];
  return s;
}
function putC(d: Uint8Array, i: number, x: number): number {
  d[i] = x;
  return d[i];
}
const a = fill(new Bytes(16)).subarray(2, 10);
const b = fill(new Plain(16)).subarray(2, 10);
const c = (fill(new Wide(16)) as any).subarray(2, 6);
for (const [name, v] of [["a", a], ["b", b], ["c", c]] as [string, any][]) {
  console.log(name, v.constructor.name, v.length, v.BYTES_PER_ELEMENT, v.byteOffset);
}
console.log("a tag", (a as any).tag());
attempt("sumA", () => sumA(a, a.length));
attempt("putA", () => putA(a, 1, 300));
attempt("sumA undefined", () => sumA(undefined as any, 2));
attempt("putA null", () => putA(null as any, 1, 3));
attempt("sumB", () => sumB(b, b.length));
attempt("putB", () => putB(b, 1, -1));
attempt("sumB null", () => sumB(null as any, 2));
attempt("putB undefined", () => putB(undefined as any, 1, 3));
attempt("sumC", () => sumC(c, c.length));
attempt("putC", () => putC(c, 1, -2));
attempt("sumC undefined", () => sumC(undefined as any, 2));
attempt("putC null", () => putC(null as any, 1, 3));
console.log(Array.from(a).join(), Array.from(b).join(), Array.from(c).join());
