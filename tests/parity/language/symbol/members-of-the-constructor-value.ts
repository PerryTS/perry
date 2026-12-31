// `Symbol` reached as a value, and in source text that is compiled at run
// time, has every well-known symbol that a compiled `Symbol.x` names.
const compiled: Record<string, symbol> = {
  asyncDispose: Symbol.asyncDispose,
  asyncIterator: Symbol.asyncIterator,
  dispose: Symbol.dispose,
  hasInstance: Symbol.hasInstance,
  isConcatSpreadable: Symbol.isConcatSpreadable,
  iterator: Symbol.iterator,
  match: Symbol.match,
  matchAll: Symbol.matchAll,
  replace: Symbol.replace,
  search: Symbol.search,
  species: Symbol.species,
  split: Symbol.split,
  toPrimitive: Symbol.toPrimitive,
  toStringTag: Symbol.toStringTag,
  unscopables: Symbol.unscopables,
};
// The text is only known when the program runs.
const suffix = process.argv.length > 100 ? "x" : "";
const value = (globalThis as any)["Sym" + "bol" + suffix];
const names = Object.getOwnPropertyNames(value);
for (const name of Object.keys(compiled)) {
  const d = Object.getOwnPropertyDescriptor(value, name)!;
  console.log(
    name,
    value[name] === compiled[name],
    new Function(`return Symbol.${name}` + suffix)() === compiled[name],
    names.includes(name),
    d.writable,
    d.enumerable,
    d.configurable,
  );
}

const bodies = [
  `const o = { [Symbol.toPrimitive]: (hint) => hint === "number" ? 7 : "p" }; return [+o, \`\${o}\`, o + 1].join();`,
  `const o = {}; o[Symbol.toStringTag] = "Tag"; return String(o);`,
  `const F = function () {}; Object.defineProperty(F, Symbol.hasInstance, { value: (x) => x === 1 }); return [1 instanceof F, 2 instanceof F].join();`,
  `const a = [1, 2, 3]; a.constructor = { [Symbol.species]: function (n) { this.made = n; } }; return a.map((x) => x).made;`,
  `return [].concat({ length: 1, 0: "a", [Symbol.isConcatSpreadable]: true }).join();`,
];
for (const body of bodies) console.log(String(new Function(body + suffix)()));
