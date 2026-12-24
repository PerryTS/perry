// CM1: method kinds on a declared prototype (generator, async, rest, arguments,
// this-capturing arrows inside) and instances made before / after edits == node.
class K {
  constructor() { this.v = 2; }
  *gen(n) { for (let i = 0; i < n; i++) yield i * this.v; }
  async later(x) { return x + this.v; }
  rest(...xs) { return xs.length + this.v; }
  args() { return arguments.length; }
  arrow() { return [1, 2, 3].map((x) => x * this.v).join("-"); }
  ["comp" + "uted"]() { return "c"; }
  "quoted name"() { return "q"; }
  42() { return "num"; }
  get g() { return this.v; }
  static s1() { return "s1"; }
  static *sg() { yield 1; }
}
class L extends K {
  rest(...xs) { return "L" + super.rest(...xs); }
  args() { return "L" + super.args(1, 2); }
  *gen(n) { yield* super.gen(n); yield "end"; }
}
const k = new K(), l = new L();
console.log(Object.getOwnPropertyNames(K.prototype).join(","));
console.log(Object.getOwnPropertyNames(L.prototype).join(","));
console.log([...k.gen(3)].join(","), [...l.gen(2)].join(","), k.rest(1, 2), l.rest(1), k.args(1, 2, 3), l.args());
console.log(k.arrow(), k.computed(), k["quoted name"](), k[42](), k.g, K.s1(), [...K.sg()].join(","));
console.log(Object.keys(K.prototype).length, K.prototype.propertyIsEnumerable("gen"), K.prototype.hasOwnProperty("computed"));
k.later(5).then((r) => console.log("later", r));
const before = new L();
L.prototype.added = function () { return "added"; };
console.log(before.added(), new L().added(), K.prototype.gen === k.gen, L.prototype.gen !== K.prototype.gen);
const names = [];
for (let i = 0; i < 12; i++) {
  class Gen { a() { return i; } b() { return i * 2; } get c() { return i * 3; } }
  const o = new Gen();
  names.push(o.a() + o.b() + o.c + ":" + Object.getOwnPropertyNames(Gen.prototype).join("/"));
}
console.log(names.join(" "));
