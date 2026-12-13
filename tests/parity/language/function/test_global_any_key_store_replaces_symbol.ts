// A store into globalThis under a computed String key may replace Symbol
// itself: a Symbol.for key stored elsewhere does not change that, and the
// calls after the replacement see the replacement.
const realSymbol = Symbol;
const name = ["Sym", "bol"].join("");
const K = Symbol.for("parity.symglob.k");
(globalThis as any)[K] = 1;
(globalThis as any)[name] = { for: (s: string) => "fake:" + s };
const K2 = Symbol.for("x");
console.log(typeof K, typeof K2, K2);
(globalThis as any)[K2] = "stored";
console.log((globalThis as any)["fake:x"], (globalThis as any)[K]);
(globalThis as any)[name] = realSymbol;
console.log(typeof Symbol.for("y"), JSON.stringify(Object.keys({ z: 0 })));
