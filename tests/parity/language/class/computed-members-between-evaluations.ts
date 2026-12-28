function make(k: string) { const key = "dyn"; let n = 0; class A { #p = "p" + k; plain = k;
  [Symbol.iterator]() { return [k, this.#p][Symbol.iterator](); } [key](o: any) { return k + this.#p + (o ? o[key]() : ""); } ["none" + "x"]() { return this.plain; }
  *[Symbol.for("g")]() { yield k; yield this.#p; } get [Symbol.toStringTag]() { return "T" + k; } get ["acc" + 1]() { return ++n + k; } [Symbol.toPrimitive](h: string) { return h + k + this.#p; } } return A; }
const A: any = make("a"), B: any = make("b");
const t = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
class S extends B {}
for (const [X, o, q] of [[A, new A(), new B()], [B, new B(), new A()], [A, new B(), new A()], [B, new A(), new B()], [B, new S(), new A()]] as any[]) { const p = X.prototype;
  console.log(t(() => [...o]), t(() => [...p[Symbol.iterator].call(o)]), t(() => p.dyn.call(o, q)), t(() => o.dyn(q)), t(() => p.nonex.call(o)), t(() => [...p[Symbol.for("g")].call(o)]), Object.prototype.toString.call(o), o.acc1, t(() => `${o}`), t(() => p[Symbol.toPrimitive].call(o, "h")), p.dyn.name, p.dyn.length, p[Symbol.iterator].name);
}
