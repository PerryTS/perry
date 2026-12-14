// A store into globalThis under a Symbol.for key writes only that
// symbol-keyed property: Symbol.for stays the builtin, the namespace calls
// after it run the builtins, and the program links no interpreter.
const K = Symbol.for("parity.symglob.api");
const g: any = globalThis;
g[K] = g[K] ?? { version: "1" };
g[K].v = 42;
const other = Symbol.for("parity.symglob.other");
Object.defineProperty(globalThis, other, { value: "o", configurable: true });
console.log(g[K].v, g[other], g[Symbol.for("parity.symglob.api")].version);
console.log(Symbol.for("parity.symglob.api") === K, typeof Symbol.for, typeof K);
console.log(JSON.stringify(Object.keys({ a: 1, b: 2 })), Math.max(3, 7));
console.log(
  Object.getOwnPropertySymbols(globalThis).filter((s) =>
    String(s.description).startsWith("parity.symglob"),
  ).length,
);
setTimeout(() => console.log("timer"), 0);
