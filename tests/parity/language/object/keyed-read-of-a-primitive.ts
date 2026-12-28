// A keyed read of a primitive goes through its prototype with the primitive as receiver.
const symbol = Symbol("k");
for (const P of [Number, String, Boolean, BigInt, Symbol].map((c: any) => c.prototype)) {
  P[3] = "three";
  P["two words"] = "words";
  P[symbol] = "sym";
  Object.defineProperty(P, 5, { configurable: true, get() { "use strict"; return typeof this; } });
  Object.defineProperty(P, "sloppy", { configurable: true, get() { return typeof this; } });
  Object.defineProperty(P, "strict", { configurable: true, get() { "use strict"; return typeof this; } });
}
const n: number = 7, z: number = 0, tiny: number = 5e-324, s: string = "ab", t: boolean = true, g: bigint = 5n, y: symbol = Symbol("q");
const row = (k: any) => [n, z, -0, tiny, NaN, Infinity, s, t, g, y].map((v: any) => v[k]).join();
for (const k of [3, 5, "3", "two words", symbol, "sloppy", "strict", 4]) console.log(String(k), row(k));
const i: number = 3;
console.log((7 as any)[3], (n as any)[3], (z as any)[i], (tiny as any)[i], (s as any)[i], (t as any)[i], (g as any)[i], (y as any)[i]);
console.log((n as any)[5], (y as any)[5], (y as any)["strict"], (y as any).strict, (y as any).sloppy);

const literal = { get strict() { "use strict"; return typeof this; }, get sloppy() { return typeof this; } };
for (const name of ["strict", "sloppy"]) {
  const get = Object.getOwnPropertyDescriptor(literal, name)!.get!;
  console.log(name, get.call(5), typeof get, Reflect.get(literal, name, "s"));
}
