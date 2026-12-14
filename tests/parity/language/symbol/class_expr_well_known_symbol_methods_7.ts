// Regression tests: well-known-symbol methods on class *expressions*.
async function* gen() { yield "d1"; }
class DeclAsync { [Symbol.asyncIterator]() { return gen(); } }
class DeclPrim { [Symbol.toPrimitive](hint: string) { return hint === "number" ? 7 : "p"; } }
class DeclHas { static [Symbol.hasInstance](v: any) { return v === 1; } }
class DeclTag { get [Symbol.toStringTag]() { return "DeclTag"; } }
(async () => {
  const got: any[] = [];
  for await (const x of new DeclAsync()) got.push(x);
  console.log(got.join(","));
  console.log(+new DeclPrim());
  console.log(1 instanceof DeclHas, 2 instanceof DeclHas);
  console.log(Object.prototype.toString.call(new DeclTag()));
})();
