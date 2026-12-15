// Object.defineProperty on a function under a well-known Symbol defines that key only.
// zod's $constructor does this per schema class (Symbol.hasInstance); the facts solver
// used to treat it as a define under any key.
function makeClass(tag: string): any {
  const F: any = function (this: any, v: number) {
    this.v = v;
  };
  Object.defineProperty(F, Symbol.hasInstance, {
    value: (x: any) => x != null && x.tag === tag,
  });
  F.init = function () {
    return tag + ":init";
  };
  F.prototype.get = function () {
    return this.v;
  };
  return F;
}

const A = makeClass("a");
const B = makeClass("b");
console.log(A.init(), B.init());
console.log(({ tag: "a" }) instanceof A, ({ tag: "a" }) instanceof B, ({ tag: "b" }) instanceof B, 5 instanceof A);
console.log(new A(3).get(), new B(4).get());

// Symbol.iterator and Symbol.toPrimitive defined on a function.
const G: any = function () {};
Object.defineProperty(G, Symbol.iterator, {
  value: function* () {
    yield 1;
    yield 2;
  },
});
Object.defineProperty(G, Symbol.toPrimitive, {
  value: (hint: string) => (hint === "number" ? 42 : "G!"),
});
G.name2 = function () {
  return "name2";
};
console.log([...G], +G, G.name2());

// A define under a computed symbol variable stays conservative: the value is reachable
// under whatever key the program picked.
function pick(n: number): symbol {
  return n > 0 ? Symbol.for("p1") : Symbol.for("p2");
}
const H: any = function () {};
const key = pick(process.argv.length);
Object.defineProperty(H, key, { value: () => "via-computed" });
H.init = function () {
  return "H.init";
};
console.log(H.init(), H[key](), Object.getOwnPropertySymbols(H).length);
