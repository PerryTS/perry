import { EventEmitter } from "node:events";

// The first class of a chain extends EventEmitter and writes no constructor; a
// class below it writes one. The first class's fields are defined after the
// emitter's own state, once, and may use `this` in every form. Each class is
// used by `new` alone: a class that escapes is constructed another way
// (fields-follow-a-dynamic-super.ts).
const ks = (o: any) => Reflect.ownKeys(o).map(String).join();
const t = (label: string, f: () => any) => {
  try { console.log(label, String(f())); } catch (e: any) { console.log(label, "THROW", e.name, e.message); }
};
const seen = (o: any) => [runs, ks(o), o.k, o.nm, o.o.q, o._eventsCount, o.listenerCount("e")].join(" | ");
let runs = 0;

class A extends EventEmitter {
  n = (runs++, 1);
  o = { q: this.n };
  h = this.on("e", () => {}) === this;
  nm = [this.constructor.name];
  k = ks(this);
}
class B extends A { b = this.nm[0] + this.n; }
class C extends A { constructor() { super(); } }
class C1 extends B { constructor() { super(); this.on("z", () => {}); } c = this.b + "c"; }
class C2 extends B { x = 1; constructor(o?: any) { super(o); } y = this.x; }
class D extends C { d = this.k.length; }
class D2 extends C { constructor() { super(); } d = this.k.length; }
class S extends B { constructor(...a: any[]) { super(...(a as [])); } s = ks(this); }
class F extends B { constructor(f: boolean) { const g = () => super(); if (f) g(); else super(); } e = ks(this); }
t("A", () => { runs = 0; return seen(new A()); });
t("B", () => { runs = 0; const o = new B(); return [seen(o), o.b]; });
t("C", () => { runs = 0; return seen(new C()); });
t("C1", () => { runs = 0; const o = new C1(); return [seen(o), o.b, o.c]; });
t("C2", () => { runs = 0; const o = new C2({ captureRejections: true }); return [seen(o), o.b, o.y]; });
t("D", () => { runs = 0; const o = new D(); return [seen(o), o.d]; });
t("D2", () => { runs = 0; const o = new D2(); return [seen(o), o.d]; });
t("S", () => { runs = 0; const o = new S(); return [seen(o), o.b, o.s]; });
t("F arrow", () => { runs = 0; const o = new F(true); return [seen(o), o.b, o.e]; });
t("F plain", () => { runs = 0; const o = new F(false); return [seen(o), o.b, o.e]; });

// Private elements are added once, and only after `super()`.
class P extends EventEmitter {
  #p = this.listenerCount("x");
  #m() { return ks(this); }
  q = this.#m();
  get p() { return this.#p; }
}
class P2 extends P { constructor() { super(); } r = this.p; }
t("private", () => { const o = new P2(); return [o.p, o.q, o.r]; });

// A key that `EventEmitter.init` does not know, and one that it stores.
class St extends EventEmitter { _maxListeners = 9; own = 1; }
class St2 extends St { constructor() { super(); } }
t("a field named like the state", () => { const o: any = new St2(); return [ks(o), o._maxListeners, o.getMaxListeners()]; });

// What a field throws leaves `super()`.
class Th extends EventEmitter { a = 1; b = (() => { throw new Error("field " + ks(this)); })(); }
class Th2 extends Th { constructor() { super(); console.log("not reached"); } }
t("throw", () => new Th2());

{
  class Q extends EventEmitter { n = 1; o = [this.n, ks(this)]; }
  class R extends Q { constructor() { super(); } z = this.o.length; }
  t("block", () => { const o = new R(); return [o.o, o.z]; });
}
const make = (v: number) => {
  class Q extends EventEmitter { n = v; o = [this.n, ks(this)]; }
  class R extends Q { constructor() { super(); } z = this.n + v; }
  return new R();
};
t("function", () => { const a = make(1), b = make(2); return [a.o, a.z, b.o, b.z]; });
for (let i = 0; i < 2; i++) {
  class Q extends EventEmitter { n = i; o = [this.n, ks(this)]; }
  class R extends Q { constructor() { super(); (this as any).w = i; } }
  t("loop", () => { const o: any = new R(); return [o.o, o.w]; });
}
