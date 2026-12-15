// R-OWNER-CV soundness: a class evaluation's owner (its self binding) holds
// the class only after the evaluation stored it. Reads that can run before
// the store, snapshots taken before the class exists, a binding written
// again, and a class evaluated once per call keep their other values.
var __commonJS = (cb: any, mod?: any) => () =>
  (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);

var require_a = __commonJS((exports: any) => {
  let seen: any = "unset";
  let size = 1;
  // A snapshot of Vec's captures runs before Vec exists (the refresh after
  // this assignment).
  size = 2;
  class Vec {
    n: number;
    constructor(n: number) { this.n = n + size; }
    static { seen = Vec; }
    static of(n: number) { return new Vec(n); }
    copy() { return new Vec(this.n); }
  }
  size = 3;
  console.log("static block saw class:", seen === Vec);
  console.log("of/copy:", Vec.of(1).n, Vec.of(1).copy().n, Vec.of(1).copy() instanceof Vec);
  exports.Vec = Vec;
});

var require_b = __commonJS((exports: any) => {
  const { Vec } = require_a();
  class Node { v = new Vec(10); twice() { return new Vec(this.v.n).copy(); } }
  exports.run = () => new Node().twice().n;
});

console.log("run:", require_b().run());

// A computed key that calls a function reading the class.
function computedKey() {
  try {
    const f = () => C;
    class C { [String(f())]() { return 1; } static m() { return new C(); } }
    return "no throw " + (C.m() instanceof C);
  } catch (e: any) {
    return e.constructor.name;
  }
}
console.log("computed key:", computedKey());

// Heritage that calls a function reading the class.
function heritage() {
  try {
    const g = (): any => C;
    class C extends (g() || Object) { static m() { return new C(); } }
    return "no throw " + (C.m() instanceof C);
  } catch (e: any) {
    return e.constructor.name;
  }
}
console.log("heritage:", heritage());

// A class expression evaluated once per call: each evaluation's methods
// construct their own class.
function make(tag: string) {
  const K = class Inner {
    static tag = tag;
    who() { return Inner.tag; }
    clone() { return new Inner(); }
  };
  return K;
}
const A = make("a");
const B = make("b");
console.log("per call:", A === B, new A().clone().who(), new B().clone().who(),
  new B().clone() instanceof A, new A().clone() instanceof A);

// A declaration in a function called twice.
function make2(tag: string) {
  class D { static tag = tag; clone() { return new D(); } get t() { return D.tag; } }
  return D;
}
const X = make2("x");
const Y = make2("y");
console.log("decl per call:", new X().clone().t, new Y().clone().t, new Y().clone() instanceof X);

// The class binding written again after the class: reads see the new value.
var require_c = __commonJS((exports: any) => {
  class W { k() { return "W"; } static make() { return new W(); } }
  const first = W.make().k();
  (W as any) = class { k() { return "W2"; } };
  exports.r = [first, new W().k(), W.make === undefined];
});
console.log("rebound:", require_c().r.join());

// An early return before the class: the refresh before it sees no class.
function early(flag: boolean) {
  let x = 1;
  if (flag) return "early " + x;
  x = 2;
  class E { get x() { return x; } self() { return new E(); } }
  return new E().self().x;
}
console.log("early:", early(true), early(false));

// The class name rebound from a sibling class's method and from a closure.
var require_d = __commonJS((exports: any) => {
  class V { static make(): any { return new V(); } tag() { return "V"; } }
  class S { reset() { (V as any) = class { tag() { return "R"; } static make(): any { return new this(); } }; } }
  const before = new V().tag();
  new S().reset();
  exports.r = [before, new V().tag(), V.make().tag()];
});
console.log("member write:", require_d().r.join());
var require_e = __commonJS((exports: any) => {
  class V2 { static make(): any { return new V2(); } tag() { return "V2"; } }
  const swap = () => { (V2 as any) = class { tag() { return "R2"; } static make(): any { return new this(); } }; };
  const before = new V2().tag();
  swap();
  exports.r = [before, new V2().tag(), V2.make().tag()];
});
console.log("closure write:", require_e().r.join());

// The static parent's binding rebound before the class: K's one evaluation is
// not its template's shared first evaluation (the fresh path), so no
// first-evaluation snapshot runs after the snapshots taken before K.
function idf(v: any) { return v; }
var require_f = __commonJS((exports: any) => {
  class P { hi() { return "P"; } }
  let x: any = "s";
  x = 2;
  const P0 = P;
  (P as any) = class extends P0 {};
  const warm = new P().hi();
  idf(x = { o: 1 });
  class K extends P {
    static mk() { return new K(); }
    static sx() { return typeof x; }
    static self() { return K; }
    get x() { return typeof x; }
  }
  exports.r = [warm, K.mk().hi(), K.mk().x, K.sx(), K.mk() instanceof K,
    K.self() === K, new (K.self())().x];
});
console.log("rebound parent:", JSON.stringify(require_f().r));
