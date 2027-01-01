// A getter that returns a function, a class or a symbol leaves its key out of
// an object; in an array it is null.
const f = () => 1;
class C { get a() { return f; } b = 1; }
const cases: any = {
  own: { get a() { return f; }, b: 1 },
  only: { get a() { return f; } },
  symbol: { get a() { return Symbol("q"); }, b: 1 },
  undef: { get a() { return undefined; }, b: 1 },
  cls: { get a() { return C; }, b: 1 },
  defined: Object.defineProperty({ b: 1 }, "a", { get() { return f; }, enumerable: true }),
  array: Object.defineProperty([1, 2, 3], "1", { get() { return f; }, enumerable: true }),
  nested: { x: { get a() { return f; } }, y: [{ get a() { return f; }, c: 2 }] },
  bound: { get a() { return f.bind(null); }, b: 1, get c() { return console.log; }, get d() { return Array; } },
};
for (const k in cases) {
  const v = cases[k];
  console.log(k, JSON.stringify(v), JSON.stringify(v, null, 2), JSON.stringify(v, ["a", "b"]), JSON.stringify(v, (_k, x) => x));
}
