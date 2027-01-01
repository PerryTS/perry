// A class factory called from a member of a class that it made.
const show = (n: string, f: () => any) => { try { console.log(n, JSON.stringify(f())); } catch (e: any) { console.log(n, e.name, e.message); } };
class Root {}
const make = (Base: any, key: any): any => class extends Base {
  #p = key;
  [key] = key;
  static again(k: string) { return make(this, k); }
  static fresh(k: string) { return make(Root, k); }
  more(k: string) { void this.#p; return make(Root, k); }
  get g() { return make(Root, "g"); }
};
const A = make(Root, "a");
show("static again", () => new (A.again("b"))());
show("static fresh", () => new (A.fresh("c"))());
show("method", () => new (new A().more("d"))());
show("getter", () => new (new A().g)());
const B = make(A, "e");
show("B.again", () => new (B.again("f"))());
show("B.more", () => new (new B().more("h"))());
const ctor = (Base: any, key: any, depth: number): any => class extends Base {
  [key] = 1;
  inner: any;
  constructor() { super(); if (depth > 0) this.inner = new (ctor(Root, key + "x", depth - 1))(); }
};
show("ctor", () => new (ctor(Root, "k", 2))());
const two = (a: any, b: () => any): any => class { [a] = 1; [b()] = 2; };
show("nested", () => { let I: any; const O = two("o1", () => { I = two("i1", () => "i2"); return "o2"; }); return [new O(), new I()]; });
show("throws", () => { try { two("t1", () => { throw new Error("x"); }); } catch {} return new (two("t2", () => "t3"))(); });
const loop: any[] = []; for (const k of ["l1", "l2", "l3"]) loop.push(class { [k] = k; static { (this as any).made = k; } });
show("loop", () => loop.map((C) => [new C(), C.made]));
const init = (Base: any, k: string, d: number): any => class extends Base { static sub = d ? init(Root, k + "s", d - 1) : null; [k] = 1; };
show("static init", () => { const C = init(Root, "q", 1); return [new C(), new C.sub()]; });
export {};
