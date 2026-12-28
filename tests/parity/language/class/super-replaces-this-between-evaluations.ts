// A base constructor may give the derived one another `this`.
const T = (n: string, f: any) => { try { console.log(n, ...[f()].flat()); } catch (e) { console.log(n, String(e)); } };
const mixin = (Base: any) => class N extends Base { #x: any; constructor(...a: any[]) { super(...a); this.#x = N; } own(): any { return this.#x === N; } #p() { return this.#x; } deep(): any { return [this.#p() === N, ...(super.deep ? super.deep() : [])]; } get acc() { return this.#x === N; } };
class Returns { constructor() { return Object.create(new.target.prototype); } }
for (const [name, Base] of [["Object", Object], ["Map", Map], ["Array", Array], ["Error", Error], ["Returns", Returns]] as any) {

  const A = mixin(Base), B = mixin(A), C = mixin(B), D = mixin(B);
  T(name + " a", () => { const o: any = new A(); return [o.own(), o.acc, ...o.deep()]; });
  T(name + " c", () => { const o: any = new C(); return [o.own(), o.acc, ...o.deep()]; });
  T(name + " d", () => { const o: any = new D(); return [o.own(), C.prototype.own.call(new C())]; });
  T(name + " foreign", () => D.prototype.own.call(new C()));
}
// The replacement is an instance of another evaluation of the same class.
const stamp = (Base: any) => class S extends Base { #tag: any; constructor(o: any, tag: any) { super(o); this.#tag = tag; } static read(o: any) { return o.#tag; } };
class Identity { constructor(o: any) { return o; } }
const S1 = stamp(Identity), S2 = stamp(Identity), S3 = stamp(Identity);
const target: any = {}; new S1(target, "one"); new S2(target, "two"); new S3(target, "three");
T("stamps", () => [S1.read(target), S2.read(target), S3.read(target)]);
const plain = (tag: any) => class P { #x = tag; x() { return this.#x; } };
const P1 = plain("p1"), P2 = plain("p2");
const other = (Base: any) => class P3 extends Base { #x: any; constructor(o: any) { super(o); this.#x = "p3"; } static read(o: any) { return o.#x; } };
const O1 = other(Identity), O2 = other(Identity); const inst: any = new P2(); new O1(inst); new O2(inst);
T("on an instance", () => [O1.read(inst), O2.read(inst), inst.x()]);
const self = (seed: any) => class Q extends Identity { #x: any; constructor(o: any) { super(o); this.#x = seed; } static read(o: any) { return o.#x; } };
const Q1 = self("q1"), Q2 = self("q2"); const q: any = new Q1({}); new Q2(q);
T("on an instance of the same class", () => [Q1.read(q), Q2.read(q)]);
