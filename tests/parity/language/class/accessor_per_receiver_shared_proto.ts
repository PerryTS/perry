// Rule R-ACC-RECV: one getter on a prototype two classes share runs on
// each receiver; each read gets what its own receiver holds.
class P { lm = 7; }
class K1 { f: any = ""; }
class K2 { f: any = ""; }
const k1 = new K1(), k2 = new K2();
class Base {}
class C1 extends Base { g: any = 1.5; }
class C2 extends Base { g: any = new P(); }
Object.defineProperty(Base.prototype, "gg", { get(this: any) { return this.g; }, configurable: true });
const c1: any = new C1(), c2: any = new C2();
k1.f = c1.gg;
k2.f = c2.gg;
console.log(typeof k1.f, k1.f + 1, typeof k2.f, k2.f.lm);
